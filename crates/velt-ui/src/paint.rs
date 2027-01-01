//! Top-level paint entry points and paper-theme body painting for `VeltUi`.

use super::*;

impl VeltUi {
    /// Request a new paint after EndPaint validates the failed frame.
    pub fn take_retry_paint(&self) -> bool {
        self.painter.take_retry_paint()
    }

    pub fn paint(&mut self, hwnd: HWND, state: &AppState) {
        self.release_inactive_tab_data();
        if self.perf_compact
            && (self.active_tab != ActiveTab::Performance
                || self.active_metric == PerfMetric::History)
        {
            self.set_perf_compact(false);
        }
        let t = self.theme;
        let clear = if self.uses_left_nav() {
            t.sky
        } else {
            t.surface
        };
        if self.painter.begin(hwnd, clear).is_err() {
            return;
        }
        self.paint_body(state);
        self.painter.end();
        self.publish_accessibility(hwnd, state);
    }

    #[cfg(test)]
    pub(crate) fn paint_offscreen(
        &mut self,
        target: windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        width: u32,
        height: u32,
        state: &AppState,
    ) -> windows_core::Result<()> {
        self.paint_offscreen_at_dpi(target, width, height, 96, state)
    }

    #[cfg(test)]
    pub(crate) fn paint_offscreen_at_dpi(
        &mut self,
        target: windows::Win32::Graphics::Direct2D::ID2D1RenderTarget,
        width: u32,
        height: u32,
        dpi: u32,
        state: &AppState,
    ) -> windows_core::Result<()> {
        self.set_dpi(dpi);
        self.resize(width, height, dpi);
        self.release_inactive_tab_data();
        let t = self.theme;
        let clear = if self.uses_left_nav() {
            t.sky
        } else {
            t.surface
        };
        self.painter.begin_offscreen(target, width, height, clear)?;
        self.paint_body(state);
        self.painter.end_offscreen()
    }

    // All three shells reserve the same space for missing or stale data. Don't leave a stale list interactive after a failed query.
    pub(crate) fn data_viewport(&self, state: &AppState, area: Rect) -> Option<Rect> {
        use velt_core::i18n::choose;
        if self.page_read_failed
            && matches!(self.active_tab, ActiveTab::Startup | ActiveTab::Services)
        {
            self.painter.draw_text(
                choose(
                    "读取失败，正在重试 · 按 F5 立即刷新",
                    "Read failed. Retrying · F5 to refresh now",
                ),
                area,
                FontStyle::Body,
                TextAlign::Center,
                &self.theme.text_1,
            );
            return None;
        }
        if !matches!(
            self.active_tab,
            ActiveTab::Processes
                | ActiveTab::Performance
                | ActiveTab::MemoryCleaner
                | ActiveTab::Hunter
        ) {
            return Some(area);
        }
        let status = if self.sample_failure.is_some() {
            if state.latest.is_some() {
                choose(
                    "采样中断 · 数据已过期 · 按 F5 重试",
                    "Sampling interrupted · Data out of date · F5 to retry",
                )
            } else {
                choose(
                    "尚未取得采样 · 按 F5 重试",
                    "No samples available · F5 to retry",
                )
            }
        } else if (state.paused || state.ctrl_frozen)
            && (self.active_tab == ActiveTab::Performance
                || self.uses_left_nav() && self.active_tab == ActiveTab::Processes)
        {
            choose(
                "视图已冻结 · 后台仍在监控",
                "View frozen · Monitoring continues",
            )
        } else {
            return Some(area);
        };
        let banner = Rect::new(area.x, area.y, area.w, 26.0);
        self.painter
            .fill_rect(banner, &fade_color(self.theme.amber, 0.13));
        self.painter.draw_text(
            status,
            banner,
            FontStyle::Small,
            TextAlign::Center,
            &self.theme.text_1,
        );
        Some(Rect::new(
            area.x,
            area.y + banner.h,
            area.w,
            (area.h - banner.h).max(0.0),
        ))
    }

    pub(crate) fn paint_body(&mut self, state: &AppState) {
        self.toast_rect = None;
        self.service_progress_visible.set(false);
        #[cfg(feature = "theme-fluent")]
        if self.is_fluent() {
            self.paint_fluent_body(state);
            self.sync_toast_hover();
            self.paint_title_tooltip();
            return;
        }
        #[cfg(feature = "theme-neutral")]
        if self.is_neutral() {
            self.paint_neutral_body(state);
            self.sync_toast_hover();
            self.paint_title_tooltip();
            return;
        }
        self.paint_paper_body(state);
        self.sync_toast_hover();
        #[cfg(feature = "theme-switcher")]
        self.paint_theme_switch();
        self.paint_title_tooltip();
    }

    pub(crate) fn paint_paper_body(&mut self, state: &AppState) {
        let t = self.theme;

        self.permission_status_rect = None;
        self.hit_regions.clear();
        self.dbl_regions.clear();
        self.rclick_regions.clear();
        self.context_titles.clear();
        self.col_dividers.clear();
        self.mem_comp_rect = Rect::default();
        self.perf_chart_rect = Rect::default();
        self.cpu_grid = tabs::performance::CpuGrid::default();
        self.heatmap_cells.clear();
        self.col_menu_anchor = Rect::default();
        self.drawer_edge_x = None;
        self.drawer_panel_rect = Rect::default();
        self.active_ime_pos.set(None);
        self.history_hover_idx = None;
        self.text_input_rects.clear();
        self.clear_text_input_layouts();
        self.pending_icons.clear();
        self.list_scroll.thumb = Rect::default();
        self.list_scroll.content_h = 0.0;
        self.drawer_scroll.viewport = Rect::default();
        self.drawer_scroll.content_h = 0.0;
        self.switch_anim_gen = self.switch_anim_gen.wrapping_add(1);

        let (_sidebar_r, mut header_r, mut body_r) = self.compute_shell_layout();
        // The caption controls stay on the first line. Give navigation its own
        // line before the brand or search field would need to be truncated.
        let stacked =
            !self.perf_compact && self.width < if velt_core::i18n::is_en() { 960. } else { 840. };
        if stacked {
            header_r.h += 40.;
            body_r.y += 40.;
            body_r.h = (body_r.h - 40.).max(1.);
        }
        self.header_rect = header_r;
        self.metric_stage_rect = Rect::default();

        if self.process_index_rev != state.view_rev {
            self.process_indices.clear();
            if let Some(snap) = &state.latest {
                self.process_indices
                    .extend(snap.processes.iter().enumerate().map(|(i, p)| (p.pid, i)));
            }
            self.process_index_rev = state.view_rev;
        }
        self.prepare_process_items(state);
        let proc_items = std::mem::take(&mut self.cached_proc_items);
        self.draw_header(header_r, state);

        let tab_fading = self.tab_fade < 0.999;
        let tab_t = motion::Ease::paper(self.tab_fade);
        let (_tab_clip, tab_body) = if tab_fading {
            let slide_y = ((1.0 - tab_t) * 12.0).round();
            self.painter
                .fill_rect(Rect::new(body_r.x, body_r.y, body_r.w, slide_y), &t.sky_top);
            (
                Some(self.painter.push_clip(body_r)),
                Rect::new(body_r.x, body_r.y + slide_y, body_r.w, body_r.h),
            )
        } else {
            (None, body_r)
        };

        if !matches!(
            self.active_tab,
            ActiveTab::Processes | ActiveTab::Performance
        ) {
            let mut cpu_buf = [0.0f32; 60];
            let vals = if self.active_tab == ActiveTab::MemoryCleaner {
                state.mem_history.copy_values(&mut cpu_buf)
            } else {
                state.cpu_history.copy_values(&mut cpu_buf)
            };
            self.update_horizon_target(vals, 100.0);
        }

        if let Some(tab_body) = self.data_viewport(state, tab_body) {
            match self.active_tab {
                ActiveTab::Processes => self.draw_processes_tab(tab_body, state, &proc_items),
                ActiveTab::Performance => self.draw_performance_tab(tab_body, state),
                ActiveTab::Startup => self.draw_startup_tab(tab_body),
                ActiveTab::Users => self.draw_users_tab(tab_body, state),
                ActiveTab::Services => self.draw_services_tab(tab_body, state),
                ActiveTab::Hunter => self.draw_hunter_tab(tab_body, state),
                ActiveTab::MemoryCleaner => self.draw_memory_cleaner_tab(tab_body, state),
                ActiveTab::Settings => self.draw_settings_tab(tab_body, state),
                #[cfg(feature = "plus")]
                ActiveTab::Kernel => crate::plus::pages::draw_kernel(self, state, tab_body),
            }
        }
        if tab_fading {
            let veil_a = (1.0 - tab_t) * 0.86;
            if veil_a > 0.01 {
                self.painter
                    .fill_rect(body_r, &fade_color(t.surface, veil_a));
            }
        }
        drop(_tab_clip);
        self.cached_proc_items = proc_items;

        self.draw_scrollbar();

        if self.active_tab == ActiveTab::Processes
            && self.col_menu_open
            && self.col_menu_anchor.w > 0.0
        {
            self.draw_col_menu(state);
        }

        if self.modal_progress > 0.01 {
            self.draw_run_modal();
        }

        if self.restart_explorer_modal_open {
            self.draw_restart_explorer_modal();
        }

        if self.col_picker_open {
            self.draw_col_picker_modal();
        }

        if self.delete_confirm.is_some() {
            self.draw_delete_confirm_modal();
        }

        if self.wait_chain_modal.is_some() {
            self.draw_wait_chain_modal();
        }

        if self.palette_open || self.palette_progress > 0.01 {
            self.draw_command_palette(state);
        }

        if self.menu_progress > 0.01 && self.context_menu.open {
            self.draw_context_menu();
        }

        if self.update_popup_visible && !self.onboarding_open {
            self.draw_update_popup();
        }
        if self.onboarding_open {
            self.draw_onboarding_modal();
        }
        crate::toast::draw(self);
        if self.overlay.details.is_some() {
            self.draw_message_details();
        }

        if self.close_modal_open {
            self.draw_close_modal();
        }
        self.draw_extra_focus();
        if self.active_tab == ActiveTab::Processes
            && self.theme.high_contrast
            && !self.any_overlay_open()
            && !self.col_menu_open
            && let Some((pid, created)) = state.selected_process
            && let Some(hit) = self
                .hit_regions
                .iter()
                .find(|h| h.action == UiAction::SelectProcess(pid, created))
        {
            self.focus_ring(hit.rect);
        }
    }
}
