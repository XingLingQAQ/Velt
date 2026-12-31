//! State setters and data synchronization for `VeltUi` (tabs, history, startups, services, sessions, processes).

use super::*;

impl VeltUi {
    pub fn working_directory_for(
        &self,
        key: velt_core::ProcessKey,
    ) -> Option<&velt_core::WorkingDirectory> {
        self.selected_working_directory
            .as_ref()
            .filter(|(owner, _)| *owner == key)
            .map(|(_, value)| value)
    }

    /// Startup, settings import and column reset share a single visibility model.
    pub fn apply_process_columns(&mut self, settings: &velt_core::VeltSettings) {
        self.show_col_status = settings.proc_col_status;
        self.show_col_gpu = settings.proc_col_gpu;
        self.show_col_disk = settings.proc_col_disk;
        self.show_col_net = settings.proc_col_net;
        self.show_col_threads = settings.proc_col_threads;
        self.proc_extra_cols = settings.proc_extra_cols;
    }

    #[cfg(feature = "plus")]
    pub fn escape_kernel_page(&mut self) -> bool {
        if self.active_tab != ActiveTab::Kernel
            || self.any_overlay_open()
            || self.any_input_focused()
        {
            return false;
        }
        match self.plus.kernel_tab {
            PlusKernelTab::Latency => self.plus.dismiss_kernel_latency_selection(),
            PlusKernelTab::Drivers => self.close_kernel_driver_detail(),
            PlusKernelTab::Pools => self.plus.kernel_open_pool.take().is_some(),
        }
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        self.painter.set_dpi(dpi);
    }

    pub fn set_active_tab(&mut self, tab: ActiveTab) {
        if self.active_tab == tab {
            return;
        }
        #[cfg(feature = "plus")]
        if self.active_tab == ActiveTab::Kernel {
            self.plus.clear_kernel_event_hover();
        }
        if self.active_tab == ActiveTab::MemoryCleaner {
            self.cleaning.highlight(Instant::now(), None, false);
        }
        self.set_perf_compact(false);
        if self.active_tab == ActiveTab::Settings || tab == ActiveTab::Settings {
            // Settings sits in the right utility cluster, separate from the primary nav rail.
            self.nav_indicator_y = None;
            self.nav_glider_x = None;
            self.nav_glider_w = None;
        }
        if !self.uses_left_nav() {
            // Slot 6 can be a user count on one page and a service count on the next.
            self.rolling_figs.fill(RollingNumber::default());
            self.settings_enter = 1.;
        }
        self.active_tab = tab;
        self.clear_page_failure();
        self.service_start_marks.clear();
        self.memory_scroll_width = None;
        self.process_motion = Default::default();
        self.proc_expand_anim = None;
        if self.port_expand_anim.take().is_some() {
            self.port_display_cache_key = None;
        }
        #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
        {
            self.list_scroll.reset();
            self.page_motion = if self.motion_enabled && self.uses_left_nav() {
                let style = self.theme.style();
                let duration = if self.is_neutral() { 220 } else { 300 };
                Some(motion::Tween::new(
                    0.0,
                    1.0,
                    Instant::now(),
                    std::time::Duration::from_millis(duration),
                    motion::Ease::for_style(style),
                ))
            } else {
                None
            };
            #[cfg(feature = "theme-fluent")]
            if self.is_fluent() {
                self.fluent.on_tab_changed(tab);
            }
            #[cfg(feature = "theme-neutral")]
            if self.is_neutral() {
                self.neutral.on_tab_changed();
            }
        }
        self.hotkey_recording = false;
        self.metric_order_drag = None;
        self.metric_order_card = None;
        self.page_generation = self.page_generation.wrapping_add(1);
        self.clear_text_focus();
        self.col_menu_open = false;
        self.release_inactive_tab_data();
        self.close_context_menu();
        self.hit_regions.clear();
        self.dbl_regions.clear();
        self.rclick_regions.clear();
    }

    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    pub(crate) fn page_entrance(&self) -> f32 {
        self.page_motion.map_or(1.0, |t| t.value(Instant::now()))
    }

    /// Whether only the selected live performance graph is shown.
    pub fn perf_compact(&self) -> bool {
        self.perf_compact
    }

    /// Switches the live performance shell without changing the resource or CPU view.
    #[inline(never)]
    pub fn set_perf_compact(&mut self, compact: bool) {
        self.perf_compact = compact
            && self.active_tab == ActiveTab::Performance
            && self.active_metric != PerfMetric::History;
        self.clear_text_focus();
        self.reset_scroll();
        self.perf_nav_scroll = ScrollState::default();
        self.layout_cache_key = None;
        self.hit_regions.clear();
        self.dbl_regions.clear();
    }

    pub fn begin_hotkey_recording(&mut self) {
        self.begin_hotkey_recording_slot(2);
    }

    pub fn begin_hotkey_recording_slot(&mut self, slot: u8) {
        self.clear_text_focus();
        self.hotkey_recording = true;
        self.hotkey_recording_slot = Some(slot.min(3));
        self.hotkey_error = None;
    }

    /// Consumes recorder keys; only a valid chord finishes recording.
    pub fn record_hotkey(&mut self, vk: u16, modifiers: u8) -> Option<velt_core::HotkeyConfig> {
        if !self.hotkey_recording {
            return None;
        }
        if vk == 0x1B {
            self.hotkey_recording = false;
            self.hotkey_recording_slot = None;
            self.hotkey_error = None;
            return None;
        }
        if matches!(vk, 0x10..=0x12 | 0x5B..=0x5C | 0xA0..=0xA5) {
            return None;
        }
        let hotkey = velt_core::HotkeyConfig::new(modifiers, vk);
        if hotkey.is_some() {
            self.hotkey_recording = false;
            self.hotkey_error = None;
        } else {
            self.hotkey_error = Some(velt_core::i18n::strings().ui_nav.toast_hotkey_need_modifier);
        }
        hotkey
    }

    pub fn clear_text_focus(&mut self) {
        self.permission_focus = None;
        self.focused_input = FocusedInput::None;
        self.text_inputs.clear_selection();
    }

    pub fn is_input_focused(&self, input: FocusedInput) -> bool {
        self.focused_input == input
    }

    /// Returns cached protection information for an exact `(pid, create_time)` instance.
    #[cfg(feature = "plus")]
    pub fn process_protection(
        &self,
        pid: u32,
        create_time: i64,
    ) -> Option<velt_core::plus::ProcessProtectionInfo> {
        if let Some((selected_pid, selected_ct, prot)) = &self.selected_protection
            && *selected_pid == pid
            && *selected_ct == create_time
        {
            return Some(*prot);
        }
        self.protection_cache.get(&(pid, create_time)).copied()
    }

    pub fn any_input_focused(&self) -> bool {
        self.focused_input != FocusedInput::None
    }

    pub fn set_focused_input(&mut self, input: FocusedInput) {
        self.permission_focus = None;
        self.focused_input = input;
        if let Some(slot) = input.slot() {
            self.text_inputs.focus(slot);
        } else {
            self.text_inputs.clear_selection();
        }
    }

    pub(crate) fn release_inactive_tab_data(&mut self) {
        if self.active_tab != ActiveTab::Processes {
            self.cached_proc_items = Vec::new();
            self.proc_cache_key = None;
            self.selected_detail = None;
            self.selected_env = None;
            self.selected_working_directory = None;
            self.selected_trust = None;
            self.selected_threads = Vec::new();
            self.selected_handles = Vec::new();
            self.selected_modules = Vec::new();
        }
        if self.active_tab != ActiveTab::Services {
            self.services = Vec::new();
            self.service_name_keys = Vec::new();
            self.cached_svc_indices = Vec::new();
            self.svc_cache_key = None;
        }
        if self.active_tab != ActiveTab::Users {
            self.sessions = Vec::new();
            self.session_read_state = SessionReadState::Loading;
            self.expanded_sessions.clear();
            self.expanded_user_groups.clear();
            self.cached_users = Vec::new();
            self.user_cache_key = None;
            self.users_initial_expansion_done = false;
            self.users_flat_rows = Vec::new();
            self.users_row_geometry = Vec::new();
            self.users_motion = Default::default();
            self.users_flat_key = None;
        }
        if self.active_tab != ActiveTab::Startup {
            self.startups = Vec::new();
            self.startup_id_keys = Vec::new();
            self.startup_exes = Vec::new();
            self.startup_enabled = 0;
        }
        if self.active_tab != ActiveTab::Hunter {
            #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
            {
                self.fluent.port_rev = None;
                self.fluent.port_keys = Vec::new();
                self.fluent.group_names = Vec::new();
            }
            self.hunter_lockers = Vec::new();
            self.hunter_queried_path = None;
            self.hunter_query_pending = false;
            self.hunter_selected_summary = None;
            self.hunter_error = None;
        }
        if self.active_tab != ActiveTab::Hunter || self.hunter_mode != HunterMode::Port {
            self.cached_ports = Vec::new();
            self.port_cache_key = None;
        }
        if self.active_tab != ActiveTab::Performance {
            self.clear_history();
        }
    }

    /// Releases on-demand history and heatmap buffers when leaving the history view or hiding.
    pub fn clear_history(&mut self) {
        if !self.history_points.is_empty() {
            self.history_points = Arc::from([]);
        }
        self.history_cpu.clear();
        self.history_cpu.shrink_to_fit();
        self.history_x.clear();
        self.history_x.shrink_to_fit();
        self.history_breaks = Vec::new();
        self.heatmap_anomalies.clear();
        self.heatmap_anomalies.shrink_to_fit();
        self.heatmap_data = velt_state::HourlyHeatmap30d::default();
        self.history_display_range = None;
        self.history_pinned_idx = None;
        self.history_cache_key = None;
        self.history_point_key = None;
        self.heatmap_cache_key = None;
        self.perf_text_key = None;
    }

    pub fn set_history(&mut self, points: Arc<[HistoryPoint]>) {
        self.history_points = points;
        self.history_cache_key = None;
        self.heatmap_cache_key = None;
    }

    pub fn set_startups(&mut self, items: Vec<StartupItem>) {
        if self.context_menu.open
            && let Some(ContextAnchor::StartupId(id)) = &self.context_menu.anchor
            && !items.iter().any(|item| &item.id == id)
        {
            self.close_context_menu();
            self.show_toast(velt_core::i18n::strings().ui_nav.toast_startup_missing);
        }
        self.startup_exes = items
            .iter()
            .map(|item| extract_exe_from_cmd(&item.command))
            .collect();
        self.startup_enabled = items.iter().filter(|item| item.enabled).count();
        self.startup_id_keys = items
            .iter()
            .map(|item| Arc::from(item.id.as_str()))
            .collect();
        self.clear_page_failure();
        self.startups = items;
    }

    pub fn adjacent_process(
        &mut self,
        state: &AppState,
        previous: bool,
    ) -> Option<(usize, (u32, i64))> {
        if self.active_tab != ActiveTab::Processes {
            return None;
        }
        self.prepare_process_items(state);
        let mut rows = self
            .cached_proc_items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                item.focus_key(state.mode).map(|identity| (index, identity))
            });
        let candidate = if let Some(identity) = state.selected_process {
            let mut seen = None;
            let mut selected = None;
            while let Some(current) = rows.next() {
                if current.1 == identity {
                    selected = Some(if previous {
                        seen.unwrap_or(current)
                    } else {
                        rows.next().unwrap_or(current)
                    });
                    break;
                }
                seen = Some(current);
            }
            selected?
        } else if previous {
            rows.next_back()?
        } else {
            rows.next()?
        };
        state.is_process_live(candidate.1).then_some(candidate)
    }

    pub fn track_service_start(
        &mut self,
        name: Arc<str>,
        in_flight: Arc<std::sync::atomic::AtomicBool>,
    ) {
        self.service_starts.retain(|(key, _)| key != &name);
        self.service_starts.push((name, in_flight));
    }

    pub fn service_start_pending(&self, name: &str) -> bool {
        self.service_starts.iter().any(|(key, flag)| {
            key.as_ref() == name && flag.load(std::sync::atomic::Ordering::Acquire)
        })
    }

    pub fn set_services(&mut self, services: Vec<ServiceInfo>) {
        self.set_services_at(services, Instant::now());
    }

    pub(crate) fn set_services_at(&mut self, services: Vec<ServiceInfo>, now: Instant) {
        self.clear_page_failure();
        use velt_core::ServiceStatus::{Running, StartPending};

        if self.context_menu.open
            && let Some(ContextAnchor::ServiceName(name)) = &self.context_menu.anchor
            && !services.iter().any(|svc| &svc.name == name)
        {
            self.close_context_menu();
            self.show_toast(velt_core::i18n::strings().ui_nav.toast_service_missing);
        }
        if self.active_tab == ActiveTab::Services && self.motion_enabled {
            let ease = motion::Ease::for_style(self.theme.style());
            let duration = std::time::Duration::from_millis(200);
            for service in services.iter().filter(|s| s.status == Running) {
                let name = service.name.as_str();
                let just_started = self
                    .service_starts
                    .iter()
                    .any(|(key, _)| key.as_ref() == name)
                    && self
                        .services
                        .iter()
                        .any(|s| s.name == name && s.status != service.status);
                if just_started {
                    let tween = motion::Tween::new(0.0, 1.0, now, duration, ease);
                    if let Some((_, prev)) = self
                        .service_start_marks
                        .iter_mut()
                        .find(|(key, _)| key.as_ref() == name)
                    {
                        *prev = tween;
                    } else {
                        self.service_start_marks.push((Arc::from(name), tween));
                    }
                }
            }
        }
        self.service_name_keys = services
            .iter()
            .map(|svc| Arc::from(svc.name.as_str()))
            .collect();
        self.services = services;
        self.service_starts.retain(|(key, flag)| {
            self.services.iter().any(|s| {
                s.name == key.as_ref()
                    && (s.status == StartPending
                        || (s.status != Running && flag.load(std::sync::atomic::Ordering::Acquire)))
            })
        });
        self.svc_cache_key = None;
    }

    pub(crate) fn service_running_mark(&self, name: &str, now: Instant) -> f32 {
        self.service_start_marks
            .iter()
            .find(|(key, _)| key.as_ref() == name)
            .map_or(1.0, |(_, tween)| tween.value(now))
    }

    pub fn set_sessions(&mut self, sessions: Vec<UserSession>) -> bool {
        self.update_sessions(sessions, SessionReadState::Ready)
    }

    pub fn set_session_read_failed(&mut self) -> bool {
        self.update_sessions(Vec::new(), SessionReadState::Failed)
    }

    fn update_sessions(
        &mut self,
        sessions: Vec<UserSession>,
        read_state: SessionReadState,
    ) -> bool {
        let state_changed = self.session_read_state != read_state;
        self.session_read_state = read_state;
        if self.sessions == sessions {
            return state_changed;
        }
        if let Some(DeleteConfirmTarget::Logoff { session }) = &self.delete_confirm
            && !sessions.iter().any(|current| session.same_login(current))
        {
            self.cancel_delete_confirm();
        }
        if let Some(ContextAnchor::UserSession(id)) = self.context_menu.anchor
            && !self
                .sessions
                .iter()
                .find(|s| s.session_id == id)
                .is_some_and(|prior| {
                    sessions
                        .iter()
                        .any(|current| prior.same_login(current) && prior.state == current.state)
                })
        {
            self.close_context_menu();
        }
        // A session ID is a reusable slot. Remove state inherited from a prior
        // login, but preserve expansion when the same session reconnects.
        let replaced = |id| {
            self.sessions
                .iter()
                .find(|s| s.session_id == id)
                .is_some_and(|old| {
                    !sessions
                        .iter()
                        .any(|current| old == current || old.same_login(current))
                })
        };
        self.expanded_sessions.retain(|id| !replaced(*id));
        self.expanded_user_groups.retain(|(id, _)| !replaced(*id));
        self.users_motion.retain_logins(|id| !replaced(id));
        // The old frame may still be visible until the next paint. Its hit
        // regions must not resolve a reused ID to the newly enumerated login.
        if self.active_tab == ActiveTab::Users {
            self.hit_regions.clear();
            self.dbl_regions.clear();
            self.rclick_regions.clear();
        }
        self.sessions = sessions;
        self.user_cache_key = None;
        true
    }

    pub fn needs_ports(&self, state: &AppState) -> bool {
        match self.active_tab {
            ActiveTab::Performance => true,
            ActiveTab::Hunter => self.hunter_mode == HunterMode::Port,
            ActiveTab::Processes => {
                state.mode == ViewMode::Pro || !state.search_query.trim().is_empty()
            }
            _ => false,
        }
    }

    pub(crate) fn prepare_process_items(&mut self, state: &AppState) {
        if self.active_tab != ActiveTab::Processes {
            return;
        }
        let same_view_params = self.proc_expanded_groups == state.expanded_groups
            && self.proc_collapsed_nodes == state.collapsed_tree_pids
            && self.proc_collapsed_categories == state.collapsed_categories
            && self.proc_leak_filter == state.leak_filter_only
            && self.proc_cache_key.as_ref().is_some_and(|k| {
                (k.1, k.2, k.3, k.4, k.5, k.6.as_str())
                    == (
                        state.mode,
                        state.filter,
                        state.sort,
                        state.sort_asc,
                        state.tree_view,
                        state.search_query.as_str(),
                    )
            });
        let same_motion_view = self.proc_cache_key.as_ref().is_some_and(|k| {
            k.1 == state.mode
                && k.2 == state.filter
                && k.5 == state.tree_view
                && k.6 == state.search_query
        });
        if !same_motion_view {
            self.proc_expand_anim = None;
        }
        let motion_compatible = same_motion_view
            && self.proc_expanded_groups == state.expanded_groups
            && self.proc_collapsed_nodes == state.collapsed_tree_pids
            && self.proc_collapsed_categories == state.collapsed_categories
            && self.proc_leak_filter == state.leak_filter_only;
        let now_hover_paused = self.is_process_hover_sort_paused();
        if self.hover_sort_paused && !now_hover_paused {
            self.proc_cache_key = None;
        }
        if same_view_params
            && (!state.leak_filter_only
                || self.proc_anomaly_timestamp == state.leak_detector.timestamp_ms())
            && self
                .proc_cache_key
                .as_ref()
                .is_some_and(|k| k.0 == state.view_rev)
        {
            self.hover_sort_paused = now_hover_paused;
            return;
        }
        let stride = self.row_height() + 1.0;
        let top_idx = (self.list_scroll.target / stride).floor().max(0.0) as usize;
        let anchor =
            if same_view_params && self.list_scroll.target > 0.5 && !self.list_scroll.dragging {
                self.cached_proc_items.get(top_idx).map(|item| {
                    if let Some(hdr) = item.category_header {
                        (Some(hdr.category), 0, 0, false)
                    } else {
                        (
                            None,
                            item.row.pid,
                            item.row.create_time,
                            item.is_group_child,
                        )
                    }
                })
            } else {
                None
            };
        let key = (
            state.view_rev,
            state.mode,
            state.filter,
            state.sort,
            state.sort_asc,
            state.tree_view,
            state.search_query.clone(),
        );
        let mut next_items = state.visible_process_items();
        if same_view_params && now_hover_paused && !self.cached_proc_items.is_empty() {
            velt_state::stabilize_process_list_order(&self.cached_proc_items, &mut next_items);
        }
        self.hover_sort_paused = now_hover_paused;
        if let Some((cat, pid, create_time, is_child)) = anchor
            && let Some(new_idx) = next_items.iter().position(|item| {
                if let Some(c) = cat {
                    item.category_header.is_some_and(|h| h.category == c)
                } else {
                    item.category_header.is_none()
                        && item.row.pid == pid
                        && item.row.create_time == create_time
                        && item.is_group_child == is_child
                }
            })
            && new_idx != top_idx
        {
            let max_scroll =
                (next_items.len() as f32 * stride + 8.0 - self.list_scroll.viewport.h).max(0.0);
            let delta = (new_idx as f32 - top_idx as f32) * stride;
            self.list_scroll.target = (self.list_scroll.target + delta).clamp(0.0, max_scroll);
            self.list_scroll.offset = (self.list_scroll.offset + delta).clamp(0.0, max_scroll);
        }
        #[cfg(feature = "theme-neutral")]
        if self.is_neutral() {
            self.neutral
                .update_batch_candidates(state.mode, &next_items);
        }
        self.process_motion.changed_order(motion_compatible);
        self.cached_proc_items = next_items;
        self.selected_row_key = None;
        self.proc_cache_key = Some(key);
        if self.proc_expanded_groups != state.expanded_groups {
            self.proc_expanded_groups.clone_from(&state.expanded_groups);
        }
        if self.proc_collapsed_nodes != state.collapsed_tree_pids {
            self.proc_collapsed_nodes
                .clone_from(&state.collapsed_tree_pids);
        }
        self.proc_collapsed_categories = state.collapsed_categories;
        self.proc_leak_filter = state.leak_filter_only;
        self.proc_anomaly_timestamp = state.leak_detector.timestamp_ms();
    }
}
