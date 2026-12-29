//! Animation ticking for `VeltUi` (theme transitions, gliders, modal/menu fades and timers).

use super::*;

impl VeltUi {
    pub fn tick_animations(&mut self, state: &AppState) -> (bool, bool) {
        self.tick_animations_at(state, Instant::now())
    }

    pub(crate) fn tick_animations_at(&mut self, state: &AppState, now: Instant) -> (bool, bool) {
        let before_a = (
            self.drawer_progress,
            self.dock_progress,
            self.modal_progress,
            self.palette_progress,
            self.menu_progress,
            self.nav_indicator_y,
            self.dtab_indicator_x,
            self.hunter_seg_x,
            self.cpu_seg_x,
            self.mem_seg_x,
            self.history_seg_x,
        );
        let before_b = (
            self.filter_underline_x,
            self.filter_underline_w,
            self.nav_glider_x,
            self.nav_glider_w,
            self.perf_glider_x,
            self.perf_glider_w,
            self.settings_glider_x,
            self.settings_glider_w,
            self.metric_glider_index,
        );
        let before_c = (
            self.mem_sweep_progress,
            self.settings_anchor_x,
            self.anim_mem_comp,
            self.tab_fade,
            self.list_scroll.offset,
            self.drawer_scroll.offset,
        );
        let toast_before = (self.toast_alpha, self.status_toast.is_some());
        let memory_thumb_dirty = self.memory_scroll_width.is_some_and(|leg| {
            self.last_tick.is_some_and(|prev| leg.is_running(prev)) || leg.is_running(now)
        });
        #[cfg(feature = "theme-fluent")]
        let sort_flip_before = self
            .last_tick
            .is_some_and(|prev| self.fluent.sort_chevron_moving(prev));
        let elapsed = self
            .last_tick
            .map_or(1.0 / 60.0, |prev| {
                now.saturating_duration_since(prev).as_secs_f32()
            })
            .clamp(0.001, 0.05);
        // Settle interpolation in one tick while keeping report dwell times independent.
        let dt = if self.motion_enabled { elapsed } else { 2.0 };
        self.last_tick = Some(now);

        let scroll_decay = 1.0 - (-38.0 * dt).exp();
        let fast_decay = 1.0 - (-26.0 * dt).exp();
        let glide_decay = 1.0 - (-17.5 * dt).exp();
        let stage_decay = 1.0 - (-15.0 * dt).exp();
        let mut active = false;
        let service_progress = self.service_progress_animating();
        active |= service_progress;
        active |= self
            .memory_scroll_width
            .is_some_and(|leg| leg.is_running(now));
        let (tooltip_pending, tooltip_changed) = self.tick_title_tooltip(now);
        active |= tooltip_pending;
        let service_mark_changed = !self.service_start_marks.is_empty();
        self.service_start_marks
            .retain(|(_, mark)| mark.is_running(now));
        active |= !self.service_start_marks.is_empty();
        // Animations owned by the theme layer (Fluent page/nav/dialog transitions,
        // the Neutral page/sidebar/curtain motion and the Velt+ theme-switch
        // curtain) are not reflected in the paper state tuples below — surface
        // them as dirty too so the UI thread actually repaints while they run
        // instead of looking frozen until the next sample.
        #[cfg(any(
            feature = "theme-fluent",
            feature = "theme-neutral",
            feature = "theme-switcher"
        ))]
        let mut theme_dirty = false;
        #[cfg(not(any(
            feature = "theme-fluent",
            feature = "theme-neutral",
            feature = "theme-switcher"
        )))]
        let theme_dirty = false;
        #[cfg(feature = "theme-fluent")]
        if self.is_fluent() {
            let changed = self.fluent.tick(dt, self.width);
            active |= changed;
            theme_dirty |= changed;
            // Include the frame at the exact end of a sort flip (not just the moving samples).
            active |= self.fluent.sort_chevron_moving(now);
            theme_dirty |= sort_flip_before;
        }
        #[cfg(feature = "theme-neutral")]
        if self.is_neutral() {
            let changed = self.neutral.tick(dt, self.width);
            active |= changed;
            theme_dirty |= changed;
        }
        #[cfg(feature = "theme-switcher")]
        {
            let changed = self.tick_theme_switch();
            active |= changed;
            theme_dirty |= changed;
        }
        #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
        if let Some(tween) = self.page_motion {
            let running = tween.is_running(now);
            if !running {
                self.page_motion = None;
            }
            active |= running;
            theme_dirty = true;
        }

        let drawer_target = if self.active_tab == ActiveTab::Processes && self.drawer_open {
            1.0
        } else {
            0.0
        };
        active |= step_toward(&mut self.drawer_progress, drawer_target, glide_decay);

        let dock_target =
            if self.active_tab == ActiveTab::Processes && state.selected_pid().is_some() {
                1.0
            } else {
                0.0
            };
        active |= step_toward(&mut self.dock_progress, dock_target, fast_decay);

        let modal_target = if self.run_modal_open { 1.0 } else { 0.0 };
        active |= step_toward(&mut self.modal_progress, modal_target, fast_decay);

        let palette_target = if self.palette_open { 1.0 } else { 0.0 };
        active |= step_toward(&mut self.palette_progress, palette_target, fast_decay);

        let menu_target = if self.context_menu.open { 1.0 } else { 0.0 };
        active |= step_toward(&mut self.menu_progress, menu_target, fast_decay);

        let nav_target = self.target_nav_indicator_y();
        if let Some(ref mut y) = self.nav_indicator_y {
            active |= step_toward(y, nav_target, fast_decay);
        }

        if let Some(ref mut fx) = self.filter_underline_x {
            active |= step_toward_px(fx, self.filter_underline_target.0, glide_decay);
        }
        if let Some(ref mut fw) = self.filter_underline_w {
            active |= step_toward_px(fw, self.filter_underline_target.1, glide_decay);
        }
        if let Some(ref mut gx) = self.nav_glider_x {
            active |= step_toward_px(gx, self.nav_glider_target.0, glide_decay);
        }
        if let Some(ref mut gw) = self.nav_glider_w {
            active |= step_toward_px(gw, self.nav_glider_target.1, glide_decay);
        }
        if let Some(ref mut px) = self.perf_glider_x {
            active |= step_toward_px(px, self.perf_glider_target.0, glide_decay);
        }
        if let Some(ref mut pw) = self.perf_glider_w {
            active |= step_toward_px(pw, self.perf_glider_target.1, glide_decay);
        }
        if let Some(ref mut sx) = self.settings_glider_x {
            active |= step_toward_px(sx, self.settings_glider_target.0, glide_decay);
        }
        if let Some(ref mut sw) = self.settings_glider_w {
            active |= step_toward_px(sw, self.settings_glider_target.1, glide_decay);
        }
        if let Some(ref mut tx) = self.svc_tab_glider_x {
            active |= step_toward_px(tx, self.svc_tab_glider_target.0, glide_decay);
        }
        if let Some(ref mut tw) = self.svc_tab_glider_w {
            active |= step_toward_px(tw, self.svc_tab_glider_target.1, glide_decay);
        }
        if let Some(index) = self.metric_glider_index.as_mut() {
            active |= step_toward(index, self.hero_metric_idx as f32, glide_decay);
        }
        let mut rolling_changed = false;
        // Matches React `.roll-s { transition: transform 0.6s cubic-bezier(0.2, 0.9, 0.2, 1) }`.
        // Rate 14 settles the odometer (max delta 9 → 0.003) in ~0.57s, so the
        // 60fps timer can park between one-second samples instead of spinning forever.
        let roll_decay = 1.0 - (-14.0 * dt).exp();
        for fig in &mut self.rolling_figs {
            if fig.step(roll_decay) {
                active = true;
                rolling_changed = true;
            }
        }
        if self.headline_swap.progress < 1.0 {
            self.headline_swap.progress = (self.headline_swap.progress + dt / 0.30).min(1.0);
            active = true;
            rolling_changed = true;
        }
        let mut horizon_changed = false;
        if self.horizon_initialized {
            // Subtle left-to-right wave cascade so switching metrics morphs the Horizon organically
            for i in 0..60 {
                let prev = self.horizon_curr[i];
                let wave_rate = 11.5 + (i as f32 / 59.0) * 5.0;
                let h_decay = 1.0 - (-wave_rate * dt).exp();
                if step_toward(&mut self.horizon_curr[i], self.horizon_target[i], h_decay) {
                    active = true;
                }
                if (self.horizon_curr[i] - prev).abs() > 1e-4 {
                    horizon_changed = true;
                }
            }
            if horizon_changed {
                self.horizon_morph_rev = self.horizon_morph_rev.wrapping_add(1);
            }
        }
        let mut mem_anim_changed = false;
        if self.mem_clean_phase == 1 {
            self.mem_clean_elapsed += elapsed;
            self.mem_sweep_progress = if self.motion_enabled {
                (self.mem_clean_elapsed / 1.12).clamp(0.0, 1.0)
            } else {
                1.0
            };
            active |= self.motion_enabled || self.mem_clean_report_ready;
            mem_anim_changed |= self.motion_enabled;
            if (!self.motion_enabled || self.mem_clean_elapsed >= 1.42)
                && self.mem_clean_report_ready
            {
                mem_anim_changed = true;
                self.mem_clean_phase = 2;
                self.mem_clean_elapsed = 0.0;
                self.mem_btn_label_anim = 0.0;
                self.mem_prev_used = None;
            }
        } else if self.mem_clean_phase == 2 {
            self.mem_clean_elapsed += elapsed;
            active = true;
            mem_anim_changed = self.motion_enabled;
            if self.mem_clean_elapsed >= 2.18 {
                mem_anim_changed = true;
                self.mem_clean_phase = 0;
                self.mem_clean_elapsed = 0.0;
                self.mem_sweep_progress = 1.0;
                self.mem_btn_label_anim = 0.0;
            }
        }
        {
            let prev_btn = self.mem_btn_label_anim;
            if step_toward(&mut self.mem_btn_label_anim, 1.0, 1.0 - (-14.0 * dt).exp()) {
                active = true;
            }
            if (self.mem_btn_label_anim - prev_btn).abs() > 1e-4 {
                mem_anim_changed = true;
            }
        }
        {
            let prev_log = self.mem_log_enter_anim;
            if step_toward(&mut self.mem_log_enter_anim, 1.0, stage_decay) {
                active = true;
            }
            if (self.mem_log_enter_anim - prev_log).abs() > 1e-4 {
                mem_anim_changed = true;
            }
        }
        {
            let hover_decay = 1.0 - (-16.0 * dt).exp();
            let dim_target = if self.mem_hover_target.is_some() && self.mem_clean_phase == 0 {
                1.0
            } else {
                0.0
            };
            let prev_dim = self.mem_hover_dim;
            if step_toward(&mut self.mem_hover_dim, dim_target, hover_decay) {
                active = true;
            }
            if (self.mem_hover_dim - prev_dim).abs() > 1e-4 {
                mem_anim_changed = true;
            }
            for i in 0..448 {
                let target = if self.mem_clean_phase == 0 {
                    self.mem_cell_lit_target[i] as f32
                } else {
                    0.0
                };
                let prev = self.mem_cell_lit[i];
                if step_toward(&mut self.mem_cell_lit[i], target, hover_decay) {
                    active = true;
                }
                if (self.mem_cell_lit[i] - prev).abs() > 1e-4 {
                    mem_anim_changed = true;
                }
            }
        }
        let process_rows_changed = self.process_motion.is_active();
        active |= process_rows_changed;
        let mut expand_changed = self.users_motion.is_active();
        if expand_changed {
            if self.users_motion.tick(now) {
                self.users_flat_key = None;
            }
            active |= self.users_motion.is_active();
        }
        if let Some(anim) = &self.proc_expand_anim {
            expand_changed = true;
            if anim.motion.active(now) {
                active = true;
            } else {
                self.proc_expand_anim = None;
            }
        }
        if let Some(anim) = &self.port_expand_anim {
            expand_changed = true;
            if anim.motion.active(now) {
                active = true;
            } else {
                self.port_expand_anim = None;
                // Purge the now fully hidden, paint-only children.
                self.port_display_cache_key = None;
            }
        }
        if let Some(ref mut ax) = self.settings_anchor_x {
            active |= step_toward_px(ax, self.settings_anchor_target, fast_decay);
        }

        for i in 0..3 {
            active |= step_toward(
                &mut self.anim_mem_comp[i],
                self.mem_comp_targets[i],
                fast_decay,
            );
        }
        let mut perf_bars_changed = false;
        if self.active_metric != self.last_perf_metric {
            self.last_perf_metric = self.active_metric;
            if self.perf_glider_x.is_some() || self.is_fluent() {
                self.perf_body_anim = 0.0;
                self.perf_user_bars_initialized = false;
                perf_bars_changed = true;
                active = true;
            }
        }
        {
            let prev_body = self.perf_body_anim;
            if step_toward(&mut self.perf_body_anim, 1.0, stage_decay) {
                active = true;
            }
            if self.perf_body_anim != prev_body {
                perf_bars_changed = true;
            }
        }
        // Smooth ~700ms ease-out bar animation matching Performance.tsx duration-700.
        // Rate 10 settles the longest bar (100 → 0.15px) in ~0.65s so the UI can
        // idle between one-second samples instead of repainting continuously.
        let bar_decay = 1.0 - (-10.0 * dt).exp();
        if self.core_vals_initialized {
            for i in 0..64 {
                let prev = self.anim_core_vals[i];
                if step_toward_px(
                    &mut self.anim_core_vals[i],
                    self.core_vals_targets[i],
                    bar_decay,
                ) {
                    active = true;
                }
                if (self.anim_core_vals[i] - prev).abs() > 1e-3 {
                    perf_bars_changed = true;
                }
            }
        }
        if self.perf_user_bars_initialized {
            for i in 0..6 {
                let prev = self.anim_perf_user_bars[i];
                if step_toward(
                    &mut self.anim_perf_user_bars[i],
                    self.perf_user_bar_targets[i],
                    bar_decay,
                ) {
                    active = true;
                }
                if (self.anim_perf_user_bars[i] - prev).abs() > 1e-4 {
                    perf_bars_changed = true;
                }
            }
        }
        if self.gpu_vram_initialized {
            let prev = self.anim_gpu_vram;
            if step_toward(&mut self.anim_gpu_vram, self.gpu_vram_target, bar_decay) {
                active = true;
            }
            if (self.anim_gpu_vram - prev).abs() > 1e-4 {
                perf_bars_changed = true;
            }
        }
        if self.startup_anim_initialized {
            let prev_r = self.anim_startup_ready;
            if step_toward(
                &mut self.anim_startup_ready,
                self.startup_ready_target,
                glide_decay,
            ) {
                active = true;
            }
            if (self.anim_startup_ready - prev_r).abs() > 1e-4 {
                perf_bars_changed = true;
            }
            for i in 0..64 {
                let prev = self.anim_startup_from[i];
                if step_toward(
                    &mut self.anim_startup_from[i],
                    self.startup_from_targets[i],
                    glide_decay,
                ) {
                    active = true;
                }
                if (self.anim_startup_from[i] - prev).abs() > 1e-4 {
                    perf_bars_changed = true;
                }
            }
        }
        let mut switch_changed = false;
        for entry in self
            .switch_anims
            .values_mut()
            .filter(|entry| entry.last_gen == self.switch_anim_gen)
        {
            let prev = entry.pos;
            entry.pos = entry.tween.value(now);
            active |= entry.tween.is_running(now);
            if entry.pos != prev {
                switch_changed = true;
            }
        }

        let dtab_target = match state.drawer_tab {
            DrawerTab::Overview => 0.0,
            DrawerTab::Scheduling => 1.0,
            DrawerTab::Modules => 2.0,
            DrawerTab::ThreadsHandles => 3.0,
            DrawerTab::Privileges => 4.0,
        };
        active |= step_toward(&mut self.dtab_indicator_x, dtab_target, fast_decay);

        let hunter_seg_target = if self.hunter_mode == HunterMode::Port {
            1.0
        } else {
            0.0
        };
        active |= step_toward(&mut self.hunter_seg_x, hunter_seg_target, fast_decay);

        let cpu_seg_target = if self.cpu_grid_mode { 1.0 } else { 0.0 };
        active |= step_toward(&mut self.cpu_seg_x, cpu_seg_target, fast_decay);

        let mem_seg_target = if self.mem_clean_deep { 1.0 } else { 0.0 };
        active |= step_toward(&mut self.mem_seg_x, mem_seg_target, fast_decay);

        let hist_seg_target = if self.history_window_7d { 1.0 } else { 0.0 };
        active |= step_toward(&mut self.history_seg_x, hist_seg_target, fast_decay);

        active |= step_toward(&mut self.tab_fade, 1.0, fast_decay);

        let snap_eps = 0.5 / ((self.painter.dpi().max(96) as f32) / 96.0);
        if (self.list_scroll.offset - self.list_scroll.target).abs() > snap_eps {
            self.list_scroll.offset +=
                (self.list_scroll.target - self.list_scroll.offset) * scroll_decay;
            if (self.list_scroll.offset - self.list_scroll.target).abs() <= snap_eps {
                self.list_scroll.offset = self.list_scroll.target;
            } else {
                active = true;
            }
        } else {
            self.list_scroll.offset = self.list_scroll.target;
        }

        if (self.drawer_scroll.offset - self.drawer_scroll.target).abs() > snap_eps {
            self.drawer_scroll.offset +=
                (self.drawer_scroll.target - self.drawer_scroll.offset) * scroll_decay;
            if (self.drawer_scroll.offset - self.drawer_scroll.target).abs() <= snap_eps {
                self.drawer_scroll.offset = self.drawer_scroll.target;
            } else {
                active = true;
            }
        } else {
            self.drawer_scroll.offset = self.drawer_scroll.target;
        }

        self.advance_toast(now);
        active |= self.toast_clock.deadline.is_some();

        if !active {
            self.last_tick = None;
        }

        let after_a = (
            self.drawer_progress,
            self.dock_progress,
            self.modal_progress,
            self.palette_progress,
            self.menu_progress,
            self.nav_indicator_y,
            self.dtab_indicator_x,
            self.hunter_seg_x,
            self.cpu_seg_x,
            self.mem_seg_x,
            self.history_seg_x,
        );
        let after_b = (
            self.filter_underline_x,
            self.filter_underline_w,
            self.nav_glider_x,
            self.nav_glider_w,
            self.perf_glider_x,
            self.perf_glider_w,
            self.settings_glider_x,
            self.settings_glider_w,
            self.metric_glider_index,
        );
        let after_c = (
            self.mem_sweep_progress,
            self.settings_anchor_x,
            self.anim_mem_comp,
            self.tab_fade,
            self.list_scroll.offset,
            self.drawer_scroll.offset,
        );
        (
            active,
            before_a != after_a
                || before_b != after_b
                || before_c != after_c
                || theme_dirty
                || switch_changed
                || tooltip_changed
                || service_mark_changed
                || service_progress
                || memory_thumb_dirty
                || rolling_changed
                || horizon_changed
                || perf_bars_changed
                || mem_anim_changed
                || expand_changed
                || process_rows_changed
                || toast_before != (self.toast_alpha, self.status_toast.is_some()),
        )
    }
}
