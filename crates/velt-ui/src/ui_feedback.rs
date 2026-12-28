//! Toast, context-menu, confirmation and hover feedback state for `VeltUi`.

use super::*;

impl VeltUi {
    pub fn show_toast(&mut self, msg: impl Into<String>) {
        if self.toast_is_alert
            && let Some(alert) = self.status_toast.take()
        {
            if self.pending_alerts.len() == 64 {
                self.pending_alerts.pop_back();
            }
            self.pending_alerts
                .push_front((alert, self.toast_target.take()));
        }
        self.toast_is_alert = false;
        self.toast_target = None;
        let msg = msg.into();
        self.remember_message(&msg);
        self.status_toast = Some(msg);
        self.toast_alpha = 1.0;
        self.toast_hold_ticks = 110;
    }

    /// Keeps simultaneous rule alerts visible one at a time.
    pub fn queue_alert(&mut self, message: String) {
        self.queue_targeted_alert(message, None);
    }

    pub fn queue_anomaly_alert(&mut self, event: velt_state::AnomalyEvent) {
        let a = event.anomaly;
        let view = velt_core::i18n::strings().ui_nav.anomaly_chip_view;
        self.queue_targeted_alert(
            format!("{} · PID {} · {view}", a.kind.label(), a.key.pid),
            Some((a.key, a.kind)),
        );
    }

    pub(crate) fn queue_targeted_alert(
        &mut self,
        message: String,
        target: Option<(velt_core::ProcessKey, velt_state::AnomalyKind)>,
    ) {
        if self.status_toast.is_none() && self.pending_alerts.is_empty() {
            self.show_toast(message);
            self.toast_target = target;
            self.toast_is_alert = true;
        } else {
            if self.pending_alerts.len() == 64 {
                self.pending_alerts.pop_front();
            }
            self.pending_alerts.push_back((message, target));
        }
    }

    pub fn sync_anomaly_notifications(&mut self, detector: &velt_state::AnomalyDetector) {
        let active = |(key, kind)| detector.alerts_for(key).any(|a| a.kind == kind && !a.muted);
        self.pending_alerts
            .retain(|(_, target)| target.is_none_or(active));
        if self.toast_target.is_some_and(|key| !active(key)) {
            self.clear_toast();
        }
    }

    pub fn dismiss_anomaly_notifications(&mut self, key: velt_core::ProcessKey) {
        self.pending_alerts
            .retain(|(_, target)| target.is_none_or(|(target_key, _)| target_key != key));
        if self
            .toast_target
            .is_some_and(|(target_key, _)| target_key == key)
        {
            self.clear_toast();
        }
    }

    pub fn clear_toast(&mut self) {
        self.toast_target = None;
        self.toast_is_alert = false;
        self.status_toast = None;
        self.toast_alpha = 0.0;
        self.toast_hold_ticks = 0;
    }

    pub fn is_context_menu_open(&self) -> bool {
        self.context_menu.open
    }

    pub fn close_context_menu(&mut self) {
        self.overlay.menu = None;
        self.overlay.submenu = None;
        self.context_menu.open = false;
        self.context_menu.anchor = None;
        self.context_menu.active_submenu = None;
        self.context_menu.submenu_rect = None;
        self.context_menu_scroll = 0.0;
        self.context_menu.submenu_scroll_y = 0.0;
        self.context_menu.submenu_anchor = None;
    }

    pub fn open_context_submenu(&mut self, idx: usize) -> bool {
        if !self.context_menu.open {
            return false;
        }
        let valid = self
            .context_menu
            .items
            .get(idx)
            .is_some_and(|item| item.enabled && !item.submenu.is_empty());
        if !valid {
            return false;
        }
        if self.context_menu.active_submenu != Some(idx) {
            self.context_menu.submenu_scroll_y = 0.0;
            self.context_menu.submenu_anchor = None;
        }
        self.context_menu.active_submenu = Some(idx);
        let alpha = self.menu_progress.clamp(0.0, 1.0);
        let (main_r, _, _) = self
            .context_menu
            .compute_main_rect(self.width, self.height, alpha);
        if let Some(parent_r) = self.context_menu.parent_item_rect(
            idx,
            self.width,
            self.height,
            self.context_menu_scroll,
            alpha,
        ) {
            let (sub_r, _) = ContextMenuState::compute_submenu_rect(
                main_r,
                parent_r,
                &self.context_menu.items[idx].submenu,
                self.width,
                self.height,
            );
            self.context_menu.submenu_rect = Some(sub_r);
        }
        true
    }

    pub fn context_process_instance(&self) -> Option<(u32, i64)> {
        if !self.context_menu.open {
            return None;
        }
        match self.context_menu.anchor {
            Some(ContextAnchor::ProcessPid(pid, created)) => Some((pid, created)),
            _ => None,
        }
    }

    pub(crate) fn is_context_pid(&self, pid: u32) -> bool {
        self.context_menu.open
            && matches!(self.context_menu.anchor, Some(ContextAnchor::ProcessPid(p, _)) if p == pid)
    }

    pub(crate) fn is_context_service(&self, name: &str) -> bool {
        self.context_menu.open
            && matches!(&self.context_menu.anchor, Some(ContextAnchor::ServiceName(n)) if n == name)
    }

    pub(crate) fn is_context_startup(&self, id: &str) -> bool {
        self.context_menu.open
            && matches!(&self.context_menu.anchor, Some(ContextAnchor::StartupId(s)) if s == id)
    }

    pub(crate) fn is_context_session(&self, sid: u32) -> bool {
        self.context_menu.open && self.context_menu.anchor == Some(ContextAnchor::UserSession(sid))
    }

    pub(crate) fn is_context_hunter_port(&self, port: &ListeningPort) -> bool {
        self.context_menu.open
            && matches!(&self.context_menu.anchor, Some(ContextAnchor::HunterPort(key)) if key.matches(port))
    }

    pub(crate) fn draw_row_accent(&self, rr: Rect) {
        self.painter
            .fill_rounded_rect(rr, 6.0, &self.theme.accent_soft);
    }

    /// Draws right-aligned action buttons and an optional trailing summary/hint label
    /// to their left (shared across Startup, Services, and Hunter header bars).
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(crate) fn draw_page_header_actions(
        &mut self,
        right_edge_x: f32,
        btn_y: f32,
        btn_h: f32,
        summary: Option<(&str, FontStyle, f32, f32, f32)>,
        buttons: &[(&str, f32)],
        make_action: &mut dyn FnMut(usize) -> UiAction,
    ) {
        let mut right = right_edge_x;
        for (idx, (label, width)) in buttons.iter().enumerate() {
            let x = if idx == 0 {
                (right - *width).round()
            } else {
                (right - 8.0 - *width).round()
            };
            self.draw_outline_btn(
                Rect::new(x, btn_y, *width, btn_h),
                label,
                false,
                false,
                make_action(idx),
            );
            right = x;
        }
        if let Some((text, font, min_left_x, text_y, text_h)) = summary {
            let avail_w = (right - 12.0 - min_left_x).max(0.0);
            if avail_w > 0.0 {
                self.painter.draw_text(
                    text,
                    Rect::new(min_left_x, text_y, avail_w, text_h),
                    font,
                    TextAlign::Right,
                    &self.theme.text_3,
                );
            }
        }
    }

    pub fn reset_scroll(&mut self) {
        self.list_scroll.offset = 0.0;
        self.list_scroll.target = 0.0;
    }

    pub fn set_settings_category(&mut self, idx: usize) {
        self.hotkey_recording = false;
        self.metric_order_drag = None;
        self.metric_order_card = None;
        self.settings_category = idx.min(tabs::settings::SETTINGS_CATEGORY_COUNT - 1);
        self.clear_text_focus();
        self.settings_reveal_rules = false;
        self.settings_search.clear();
        self.reset_scroll();
    }

    /// Opens monitoring settings and brings the rule editor into view on the next frame.
    pub fn reveal_process_rules(&mut self) {
        self.set_settings_category(tabs::settings::SETTINGS_CAT_MONITORING);
        #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
        {
            self.fluent.settings_cat = Some(tabs::settings::SETTINGS_CAT_MONITORING);
        }
        self.settings_reveal_rules = true;
    }

    pub fn scroll_to_pid(&mut self, state: &AppState, pid: u32) {
        self.prepare_process_items(state);
        if let Some(idx) = self.cached_proc_items.iter().position(|item| {
            item.focus_key(state.mode)
                .is_some_and(|key| key.0 == pid && Some(key) == state.selected_process)
        }) {
            let stride = self.row_height() + 1.0;
            let view_h = self.list_scroll.viewport.h.max(200.0);
            let y = (idx as f32 * stride - view_h * 0.35).max(0.0);
            self.list_scroll.offset = y;
            self.list_scroll.target = y;
        }
    }

    pub fn reset_drawer_scroll(&mut self) {
        self.drawer_scroll.offset = 0.0;
        self.drawer_scroll.target = 0.0;
    }

    pub fn select_hero_metric(&mut self, idx: usize) {
        self.hero_metric_idx = idx.min(4);
    }

    pub fn trigger_tab_fade(&mut self) {
        self.tab_fade = 0.25;
    }

    pub(crate) fn is_process_hover_sort_paused(&self) -> bool {
        self.hover_pause_sort
            && self.active_tab == ActiveTab::Processes
            && !self.any_overlay_open()
            && !self.col_menu_open
            && self.list_scroll.viewport.h > 1.0
            && self
                .list_scroll
                .viewport
                .contains(self.hover_pos.0, self.hover_pos.1)
    }

    pub fn any_overlay_open(&self) -> bool {
        self.run_modal_open
            || self.overlay.details.is_some()
            || self.restart_explorer_modal_open
            || self.col_picker_open
            || self.delete_confirm.is_some()
            || self.palette_open
            || self.context_menu.open
            || self.wait_chain_modal.is_some()
            || self.onboarding_open
            || self.close_modal_open
    }

    pub fn open_close_modal(&mut self) {
        if !self.close_modal_open {
            self.overlay.close_return = Some((self.active_tab, self.focused_input));
        }
        self.overlay.close = None;
        self.overlay.confirm = None;
        self.context_menu.open = false;
        self.col_menu_open = false;
        self.clear_text_focus();
        self.hotkey_recording = false;
        self.hotkey_recording_slot = None;
        self.close_modal_open = true;
        self.close_modal_remember = false;
    }

    pub fn dismiss_close_modal(&mut self) {
        self.close_modal_open = false;
        self.close_modal_remember = false;
        let restore = self.overlay.close_return.take();
        if self.run_modal_open && !self.restart_explorer_modal_open && !self.palette_open {
            self.set_focused_input(FocusedInput::RunInput);
        } else if let Some((tab, input)) = restore
            && tab == self.active_tab
            && !self.any_overlay_open()
            && input != FocusedInput::RunInput
        {
            self.set_focused_input(input);
        }
    }

    pub fn open_process_end_confirm(&mut self, preview: ProcessEndPreview) {
        self.close_context_menu();
        self.col_menu_open = false;
        self.reset_confirm_focus();
        self.delete_confirm = Some(DeleteConfirmTarget::Process(Arc::new(preview)));
    }

    pub fn open_delete_service_confirm(&mut self, name: Arc<str>) {
        self.context_menu.open = false;
        self.col_menu_open = false;
        self.reset_confirm_focus();
        self.delete_confirm = Some(DeleteConfirmTarget::Service { name });
    }

    pub fn open_delete_startup_confirm(&mut self, id: Arc<str>, name: Arc<str>, is_folder: bool) {
        self.context_menu.open = false;
        self.col_menu_open = false;
        self.reset_confirm_focus();
        self.delete_confirm = Some(DeleteConfirmTarget::Startup {
            id,
            name,
            is_folder,
        });
    }

    pub fn open_logoff_confirm(&mut self, session: UserSession) {
        self.context_menu.open = false;
        self.col_menu_open = false;
        if session.logon_time <= 0 {
            self.show_toast(
                velt_core::i18n::strings()
                    .ui_nav
                    .toast_user_session_unverified,
            );
            return;
        }
        self.reset_confirm_focus();
        self.delete_confirm = Some(DeleteConfirmTarget::Logoff { session });
    }

    pub fn take_logoff_confirmation(&mut self, session_id: u32) -> Option<UserSession> {
        let Some(DeleteConfirmTarget::Logoff { session }) = &self.delete_confirm else {
            return None;
        };
        if session.session_id != session_id
            || !self
                .sessions
                .iter()
                .any(|current| session.same_login(current))
        {
            return None;
        }
        let confirmed = session.clone();
        self.delete_confirm = None;
        Some(confirmed)
    }

    pub fn take_delete_confirmation(&mut self, action: &UiAction) -> bool {
        let matches = confirmation_matches(self.delete_confirm.as_ref(), action)
            && !matches!(
                self.delete_confirm,
                Some(DeleteConfirmTarget::Logoff { .. })
            );
        if matches {
            self.delete_confirm = None;
        }
        matches
    }

    /// Keeps keyboard dismissal inside the active confirmation.
    pub fn cancel_confirmation_on_escape(&mut self, vk: u16) -> bool {
        if self.delete_confirm.is_none() {
            return false;
        }
        if vk == 0x1B {
            self.cancel_delete_confirm();
        }
        true
    }

    pub(crate) fn reset_confirm_focus(&mut self) {
        if self.delete_confirm.is_none() {
            self.overlay.confirm_return = Some((self.active_tab, self.focused_input));
        }
        self.clear_text_focus();
        self.overlay.confirm = None;
        self.overlay.confirm_action = None;
        self.overlay.page = 0;
        self.overlay.pages = 1;
    }

    pub fn cancel_delete_confirm(&mut self) {
        if self.delete_confirm.take().is_some()
            && let Some((tab, input)) = self.overlay.confirm_return.take()
            && tab == self.active_tab
            && !self.any_overlay_open()
            && input != FocusedInput::RunInput
        {
            self.set_focused_input(input);
        }
    }

    pub fn set_port_proto_filter(&mut self, filter: PortProtoFilter) {
        self.port_proto_filter = filter;
        self.port_display_cache_key = None;
        self.reset_scroll();
    }

    pub fn set_port_state_filter(&mut self, filter: PortStateFilter) {
        self.port_state_filter = filter;
        self.port_display_cache_key = None;
        self.reset_scroll();
    }

    pub fn toggle_port_group_by_app(&mut self) {
        self.port_group_by_app = !self.port_group_by_app;
        self.port_display_cache_key = None;
        self.reset_scroll();
    }

    pub fn toggle_port_group(&mut self, key: &str) {
        if !self.expanded_port_groups.remove(key) {
            self.expanded_port_groups.insert(key.to_owned());
        }
        self.port_display_cache_key = None;
    }

    pub fn toggle_close_modal_remember(&mut self) {
        self.close_modal_remember = !self.close_modal_remember;
    }

    pub(crate) fn clamp_list_scroll(&mut self, viewport_h: f32, content_h: f32) {
        self.list_scroll.clamp(viewport_h, content_h);
    }

    pub(crate) fn clamp_drawer_scroll(&mut self, viewport_h: f32, content_h: f32) {
        self.drawer_scroll.clamp(viewport_h, content_h);
    }

    pub(crate) fn clip_regions_since(
        &mut self,
        hit_start: usize,
        dbl_start: usize,
        rclick_start: usize,
        clip: Rect,
    ) {
        ScrollState::clip_regions_since(
            &mut self.hit_regions,
            &mut self.dbl_regions,
            &mut self.rclick_regions,
            hit_start,
            dbl_start,
            rclick_start,
            clip,
        );
    }

    pub fn take_pending_icons(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_icons)
    }

    pub fn accept_icon(&mut self, path: &str, pixels: Option<velt_core::IconPixels>) {
        self.icon_key.clear();
        self.icon_key
            .extend(path.chars().flat_map(char::to_lowercase));
        self.pending_icon_set.remove(&self.icon_key);
        self.icon_cache.insert(path, pixels);
    }

    pub fn ime_position(&self) -> Option<(f32, f32)> {
        if let Some(pos) = self.active_ime_pos.get() {
            return Some(pos);
        }
        if self.focused_input == FocusedInput::Search && self.search_rect.w > 0.0 {
            Some((
                self.search_rect.x + 12.0,
                self.search_rect.y + self.search_rect.h + 4.0,
            ))
        } else {
            None
        }
    }

    pub fn update_hover(&mut self, x: f32, y: f32) -> bool {
        let old_pos = self.hover_pos;
        self.hover_pos = (x, y);
        if old_pos != (x, y) && self.context_menu.open {
            self.overlay.menu = None;
            self.overlay.submenu = None;
        }
        if self.process_hscroll.drag(x) || self.watch_hscroll.drag(x) || self.drag_scrollbar(y) {
            return true;
        }
        let mut submenu_changed = false;
        if self.context_menu.open {
            let in_sub = self
                .context_menu
                .submenu_rect
                .is_some_and(|sr| sr.contains(x, y));
            let aiming_at_submenu = self.context_menu.submenu_rect.is_some_and(|sr| {
                self.context_menu
                    .submenu_anchor
                    .is_some_and(|anchor| submenu_hover_corridor(anchor, old_pos, (x, y), sr))
            });
            if !in_sub && !aiming_at_submenu {
                let alpha = self.menu_progress.clamp(0.0, 1.0);
                let (main_r, mut iy, _) =
                    self.context_menu
                        .compute_main_rect(self.width, self.height, alpha);
                if main_r.contains(x, y) && y >= iy {
                    iy -= self.context_menu_scroll;
                    let mut next_sub = self.context_menu.active_submenu;
                    for (idx, item) in self.context_menu.items.iter().enumerate() {
                        if item.separator_before {
                            iy += MENU_SEP_H;
                        }
                        let ih = ContextMenuState::item_height(item);
                        let ir = Rect::new(main_r.x + 5.0, iy, MENU_W - 10.0, ih);
                        if ir.contains(x, y) {
                            next_sub = if item.enabled && !item.submenu.is_empty() {
                                Some(idx)
                            } else {
                                None
                            };
                            break;
                        }
                        iy += ih;
                    }
                    if next_sub != self.context_menu.active_submenu {
                        self.context_menu.submenu_scroll_y = 0.0;
                        self.context_menu.submenu_anchor = None;
                        self.context_menu.active_submenu = next_sub;
                        if next_sub.is_none() {
                            self.context_menu.submenu_rect = None;
                        }
                        submenu_changed = true;
                    }
                    if next_sub.is_some() {
                        self.context_menu.submenu_anchor = Some((x, y));
                    }
                }
            }
        }
        let action = self.hit_test(x, y);
        let row_idx = if self.any_overlay_open() {
            None
        } else {
            self.rclick_regions
                .iter()
                .rposition(|region| region.rect.contains(x, y))
                .map(|i| i as isize)
        };
        let history_idx = if self.active_tab == ActiveTab::Performance
            && self.active_metric == PerfMetric::History
            && self.history_view_mode == HistoryViewMode::System
            && !self.any_overlay_open()
            && self.history_plot.contains(x, y)
            && self.list_scroll.viewport.contains(x, y)
        {
            self.history_index_at(x)
        } else {
            None
        };
        let visual_hover = |pos: (f32, f32)| {
            if self.any_overlay_open() || self.active_tab != ActiveTab::Performance {
                return (false, None);
            }
            (
                self.active_metric == PerfMetric::Memory
                    && self.mem_comp_rect.contains(pos.0, pos.1),
                (self.active_metric == PerfMetric::History
                    && self.history_view_mode == HistoryViewMode::Heatmap30d)
                    .then(|| {
                        self.heatmap_cells
                            .iter()
                            .position(|r| r.contains(pos.0, pos.1))
                    })
                    .flatten(),
            )
        };
        let changed = (!self.any_overlay_open()
            && self.cpu_grid.hit(old_pos.0, old_pos.1) != self.cpu_grid.hit(x, y))
            || visual_hover(old_pos) != visual_hover((x, y))
            || submenu_changed
            || action != self.last_hover_action
            || row_idx != self.last_hover_row
            || history_idx != self.history_hover_idx
            || self.list_scroll.thumb.contains(x, y)
                != self.list_scroll.thumb.contains(old_pos.0, old_pos.1)
            || (self.active_tab == ActiveTab::Performance
                && self.perf_nav_scroll.thumb.contains(x, y)
                    != self.perf_nav_scroll.thumb.contains(old_pos.0, old_pos.1));
        self.history_hover_idx = history_idx;
        self.last_hover_action = action;
        self.last_hover_row = row_idx;
        changed
    }
}
