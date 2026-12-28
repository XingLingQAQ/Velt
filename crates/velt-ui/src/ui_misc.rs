//! Memory-clean animation, collapsible groups, rolling text, page header and palette suggestion helpers for `VeltUi`.

use super::*;

impl VeltUi {
    /// Returns true if `paint()` just scheduled a rolling-digit, headline-swap,
    /// horizon-morph, startup-timeline, or performance-bar animation that needs
    /// the 60fps animation timer running.
    pub fn has_pending_animation(&self) -> bool {
        #[cfg(feature = "theme-switcher")]
        if self.theme_switch.is_some() {
            return true;
        }
        #[cfg(feature = "theme-fluent")]
        if self.is_fluent() && self.fluent.is_animating() {
            return true;
        }
        #[cfg(feature = "theme-neutral")]
        if self.is_neutral() && self.neutral.is_animating() {
            return true;
        }
        if self
            .metric_glider_index
            .is_some_and(|i| (i - self.hero_metric_idx as f32).abs() > 0.002)
            || self.rolling_figs.iter().any(RollingNumber::is_animating)
        {
            return true;
        }
        if self.headline_swap.is_animating() {
            return true;
        }
        if self.perf_body_anim < 0.998 {
            return true;
        }
        if self.startup_anim_initialized
            && (self.anim_startup_ready - self.startup_ready_target).abs() > 1e-3
        {
            return true;
        }
        if self
            .svc_tab_glider_x
            .is_some_and(|x| (x - self.svc_tab_glider_target.0).abs() > 0.3)
            || self
                .svc_tab_glider_w
                .is_some_and(|w| (w - self.svc_tab_glider_target.1).abs() > 0.3)
        {
            return true;
        }
        if self.mem_clean_phase != 0
            || self.mem_btn_label_anim < 0.998
            || self.mem_log_enter_anim < 0.998
            || self.users_expand_anim < 0.998
            || self.users_group_expand_anim < 0.998
            || self.proc_expand_anim < 0.998
            || self.port_expand_anim < 0.998
        {
            return true;
        }
        let dim_target = if self.mem_hover_target.is_some() && self.mem_clean_phase == 0 {
            1.0
        } else {
            0.0
        };
        if (self.mem_hover_dim - dim_target).abs() > 2e-3 {
            return true;
        }
        if self
            .mem_cell_lit
            .iter()
            .zip(self.mem_cell_lit_target.iter())
            .any(|(&c, &t)| {
                (c - if self.mem_clean_phase == 0 {
                    t as f32
                } else {
                    0.0
                })
                .abs()
                    > 2e-3
            })
        {
            return true;
        }
        if self.horizon_initialized
            && self
                .horizon_curr
                .iter()
                .zip(self.horizon_target.iter())
                .any(|(a, b)| (a - b).abs() > 2e-3)
        {
            return true;
        }
        false
    }

    pub fn start_memory_clean_animation(&mut self) {
        self.mem_prev_used = Some(self.memory_used_cells());
        self.mem_clean_phase = 1;
        self.mem_clean_elapsed = 0.0;
        self.mem_sweep_progress = 0.0;
        self.mem_clean_report_ready = false;
        self.mem_clean_done_freed = 0;
        self.mem_btn_label_anim = 0.0;
        self.mem_hover_target = None;
        self.mem_cell_lit_target.fill(0);
    }

    pub fn finish_memory_clean_animation(&mut self, freed_bytes: u64) {
        self.mem_clean_report_ready = true;
        self.mem_clean_done_freed = freed_bytes;
        self.mem_log_enter_anim = 0.0;
        if self.mem_clean_phase == 0 {
            self.mem_clean_phase = 1;
            self.mem_clean_elapsed = 0.0;
            self.mem_sweep_progress = 0.0;
            self.mem_btn_label_anim = 0.0;
            self.mem_hover_target = None;
            self.mem_cell_lit_target.fill(0);
        }
    }

    #[inline]
    pub(crate) fn fnv1a_str(s: &str) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in s.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    pub fn trigger_users_session_expand(&mut self, session_id: u32) {
        self.users_expand_session = Some(session_id);
        self.users_expand_anim = 0.0;
    }

    pub fn trigger_users_group_expand(&mut self, session_id: u32, group_key: &str) {
        self.users_group_expand_sid = Some(session_id);
        self.users_group_expand_hash = Self::fnv1a_str(group_key);
        self.users_group_expand_anim = 0.0;
    }

    pub fn trigger_proc_group_expand(&mut self, pid: u32) {
        self.proc_expand_pid = Some(pid);
        self.proc_expand_cat = None;
        self.proc_expand_anim = 0.0;
    }

    pub fn trigger_proc_cat_expand(&mut self, cat_idx: u8) {
        self.proc_expand_cat = Some(cat_idx);
        self.proc_expand_pid = None;
        self.proc_expand_anim = 0.0;
    }

    pub fn trigger_port_group_expand(&mut self, key: &str) {
        self.port_expand_hash = Some(Self::fnv1a_str(key));
        self.port_expand_anim = 0.0;
    }

    pub(crate) fn draw_rolling_text(
        &mut self,
        slot: usize,
        text: &str,
        rect: Rect,
        style: FontStyle,
        align: TextAlign,
        color: &D2D1_COLOR_F,
    ) -> f32 {
        const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
        let fig = &mut self.rolling_figs[slot.min(11)];
        fig.update(text);
        let cur_vals = fig.cur;
        let char_count = text.chars().count().min(16);

        let digit_w = self.painter.measure_text_width("0", style).max(5.5);
        let mut total_w = 0.0_f32;
        for (i, (bidx, ch)) in text.char_indices().enumerate() {
            if ch.is_ascii_digit() && i < char_count {
                total_w += digit_w;
            } else {
                let s = &text[bidx..bidx + ch.len_utf8()];
                total_w += self.painter.measure_text_width(s, style);
            }
        }

        let start_x = match align {
            TextAlign::Left => rect.x,
            TextAlign::Right => (rect.x + rect.w - total_w).max(rect.x),
            TextAlign::Center => rect.x + ((rect.w - total_w) * 0.5).max(0.0),
        };
        let band_h: f32 = match style {
            FontStyle::HeroFigure => 34.0,
            FontStyle::Headline => 26.0,
            FontStyle::SubFigure | FontStyle::KpiValue => 22.0,
            _ => 16.0,
        };
        let clip_h = band_h.min(rect.h).max(12.0);
        let clip_y = rect.y + (rect.h - clip_h) * 0.5;
        let step = clip_h * 1.15;
        let mut cx = start_x;
        for (i, (bidx, ch)) in text.char_indices().enumerate() {
            if cx >= rect.x + rect.w + 2.0 {
                break;
            }
            if ch.is_ascii_digit() && i < char_count {
                let r = char_count - 1 - i;
                let val = cur_vals[r].clamp(0.0, 9.0);
                let d0 = (val.floor() as usize).min(9);
                let frac = (val - d0 as f32).clamp(0.0, 1.0);
                if frac < 0.004 {
                    self.painter.draw_text(
                        DIGITS[d0],
                        Rect::new(cx, rect.y, digit_w + 1.0, rect.h),
                        style,
                        TextAlign::Center,
                        color,
                    );
                } else if frac > 0.996 {
                    let d1 = (d0 + 1).min(9);
                    self.painter.draw_text(
                        DIGITS[d1],
                        Rect::new(cx, rect.y, digit_w + 1.0, rect.h),
                        style,
                        TextAlign::Center,
                        color,
                    );
                } else {
                    let d1 = (d0 + 1).min(9);
                    let _clip =
                        self.painter
                            .push_clip(Rect::new(cx - 1.0, clip_y, digit_w + 2.0, clip_h));
                    self.painter.draw_text(
                        DIGITS[d0],
                        Rect::new(cx, rect.y - frac * step, digit_w + 1.0, rect.h),
                        style,
                        TextAlign::Center,
                        &fade_color(*color, 1.0 - frac * 0.55),
                    );
                    self.painter.draw_text(
                        DIGITS[d1],
                        Rect::new(cx, rect.y + (1.0 - frac) * step, digit_w + 1.0, rect.h),
                        style,
                        TextAlign::Center,
                        &fade_color(*color, 0.45 + frac * 0.55),
                    );
                }
                cx += digit_w;
            } else {
                let s = &text[bidx..bidx + ch.len_utf8()];
                let cw = self.painter.measure_text_width(s, style);
                self.painter.draw_text(
                    s,
                    Rect::new(cx, rect.y, cw + 2.0, rect.h),
                    style,
                    TextAlign::Left,
                    color,
                );
                cx += cw;
            }
        }
        total_w
    }

    pub(crate) fn draw_headline_swap_text(
        &mut self,
        text: &str,
        rect: Rect,
        style: FontStyle,
        color: &D2D1_COLOR_F,
    ) {
        self.headline_swap.update(text);
        let prog = self.headline_swap.progress;
        let prev_len = self.headline_swap.prev_len as usize;
        let prev_buf = self.headline_swap.prev;
        if prog >= 0.998 || prev_len == 0 {
            self.painter
                .draw_text(text, rect, style, TextAlign::Left, color);
            return;
        }
        let ease = 1.0 - (1.0 - prog.clamp(0.0, 1.0)).powi(3);
        let slide = rect.h * 0.50;
        let _clip = self
            .painter
            .push_clip(Rect::new(rect.x, rect.y - 2.0, rect.w, rect.h + 4.0));
        if let Ok(prev_str) = std::str::from_utf8(&prev_buf[..prev_len]) {
            self.painter.draw_text(
                prev_str,
                Rect::new(rect.x, rect.y - slide * ease, rect.w, rect.h),
                style,
                TextAlign::Left,
                &fade_color(*color, 1.0 - ease),
            );
        }
        self.painter.draw_text(
            text,
            Rect::new(rect.x, rect.y + slide * (1.0 - ease), rect.w, rect.h),
            style,
            TextAlign::Left,
            &fade_color(*color, ease),
        );
    }

    pub(crate) fn update_horizon_target(&mut self, values: &[f32], max_val: f32) {
        // History buckets represent seconds, not sampling ticks. A partial
        // history belongs at the right edge, not stretched across one minute.
        let denom = max_val.max(1e-3);
        self.horizon_target.fill(0.0);
        for (out, &value) in self
            .horizon_target
            .iter_mut()
            .rev()
            .zip(values.iter().rev())
        {
            if value.is_finite() {
                *out = (value / denom).clamp(0.0, 1.0);
            }
        }
        if !self.horizon_initialized {
            self.horizon_curr = self.horizon_target;
            self.horizon_initialized = true;
            self.horizon_morph_rev = self.horizon_morph_rev.wrapping_add(1);
        }
    }

    pub(crate) fn draw_page_header(
        &self,
        r: Rect,
        title: &str,
        subtitle: &str,
        right_text: &str,
    ) -> Rect {
        let t = self.theme;
        let hdr = Rect::new(r.x, r.y, r.w, PAGE_HEADER_H);
        // Borderless Sky gradient band flowing seamlessly from the Topbar.
        self.painter.fill_vertical_gradient(hdr, &t.sky_top, &t.sky);

        // Editorial Headline + Subtitle in the Sky zone.
        self.painter.draw_text(
            title,
            Rect::new(hdr.x + 28.0, hdr.y + 12.0, (hdr.w - 240.0).max(80.0), 32.0),
            FontStyle::Headline,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            subtitle,
            Rect::new(hdr.x + 28.0, hdr.y + 46.0, (hdr.w - 240.0).max(80.0), 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );
        if !right_text.is_empty() {
            self.painter.draw_text(
                right_text,
                Rect::new(hdr.x + hdr.w - 216.0, hdr.y + 24.0, 188.0, 20.0),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_2,
            );
        }

        // Live breathing Horizon Curve carving the organic boundary between Sky and Sheet.
        let hz_h = 28.0;
        let hz_r = Rect::new(hdr.x, hdr.y + hdr.h - hz_h, hdr.w, hz_h);
        let stroke = fade_color(t.ink, 0.55);
        self.painter.draw_horizon_curve(
            62,
            self.horizon_morph_rev,
            hz_r,
            &self.horizon_curr,
            1.0,
            t.surface,
            stroke,
            fade_color(t.ink, 0.14),
        );

        Rect::new(
            r.x,
            r.y + PAGE_HEADER_H,
            r.w,
            (r.h - PAGE_HEADER_H).max(1.0),
        )
    }

    pub fn palette_suggestions(&self, state: &AppState) -> Arc<[(String, String, String)]> {
        let mut cache = self.palette_cache.borrow_mut();
        if cache.0 == state.view_rev && cache.1 == self.palette_input && cache.3 == self.is_elevated
        {
            return cache.2.clone();
        }
        let q = velt_core::to_lowercase_unicode(self.palette_input.trim());
        let i18n = velt_core::i18n::strings();
        let snav = &i18n.ui_nav;
        let mut items = vec![
            (
                snav.palette_kill_cmd.to_owned(),
                snav.palette_kill_desc.to_owned(),
                "kill :".to_owned(),
            ),
            (
                "lock <path>".to_owned(),
                snav.palette_lock_desc.to_owned(),
                "lock ".to_owned(),
            ),
            (
                "svc restart <name>".to_owned(),
                snav.palette_svc_desc.to_owned(),
                "svc restart ".to_owned(),
            ),
            (
                "eco <pid|name>".to_owned(),
                snav.palette_eco_desc.to_owned(),
                "eco ".to_owned(),
            ),
            (
                "trim <pid|name>".to_owned(),
                snav.palette_trim_desc.to_owned(),
                "trim ".to_owned(),
            ),
            (
                "clean mem".to_owned(),
                snav.palette_clean_gentle_desc.to_owned(),
                "clean mem".to_owned(),
            ),
            (
                "clean mem deep".to_owned(),
                snav.palette_clean_deep_desc.to_owned(),
                "clean mem deep".to_owned(),
            ),
            (
                "flush dns".to_owned(),
                snav.palette_dns_desc.to_owned(),
                "flush dns".to_owned(),
            ),
            (
                "theme dark".to_owned(),
                snav.palette_theme_dark_desc.to_owned(),
                "theme dark".to_owned(),
            ),
            (
                "theme light".to_owned(),
                snav.palette_theme_light_desc.to_owned(),
                "theme light".to_owned(),
            ),
            (
                "run".to_owned(),
                snav.palette_run_desc.to_owned(),
                "run".to_owned(),
            ),
            (
                "restart explorer".to_owned(),
                snav.palette_restart_explorer_desc.to_owned(),
                "restart explorer".to_owned(),
            ),
            (
                "elevate".to_owned(),
                i18n.ui_settings.elevate_label.to_owned(),
                "elevate".to_owned(),
            ),
            (
                snav.palette_tab_proc_cmd.to_owned(),
                snav.palette_tab_proc_desc.to_owned(),
                "tab processes".to_owned(),
            ),
            (
                snav.palette_tab_perf_cmd.to_owned(),
                snav.palette_tab_perf_desc.to_owned(),
                "tab performance".to_owned(),
            ),
            (
                snav.palette_tab_svc_cmd.to_owned(),
                snav.palette_tab_svc_desc.to_owned(),
                "tab services".to_owned(),
            ),
            (
                snav.palette_tab_users_cmd.to_owned(),
                snav.palette_tab_users_desc.to_owned(),
                "tab users".to_owned(),
            ),
            (
                snav.palette_tab_settings_cmd.to_owned(),
                snav.palette_tab_settings_desc.to_owned(),
                "tab settings".to_owned(),
            ),
        ];
        if let Some(snap) = &state.latest {
            for p in snap.processes.iter().take(40) {
                if p.pid > 4 {
                    items.push((
                        format!("{} (PID {})", p.name, p.pid),
                        snav.palette_inspect_desc.to_owned(),
                        format!("pid {}", p.pid),
                    ));
                }
            }
        }
        let suggestions = items
            .into_iter()
            .filter(|(_, _, cmd)| !self.is_elevated || cmd != "elevate")
            .filter(|(lbl, desc, cmd)| {
                q.is_empty()
                    || velt_core::to_lowercase_unicode(lbl).contains(&q)
                    || velt_core::to_lowercase_unicode(desc).contains(&q)
                    || velt_core::to_lowercase_unicode(cmd).contains(&q)
            })
            .take(8)
            .collect::<Vec<_>>();
        cache.0 = state.view_rev;
        cache.1.clone_from(&self.palette_input);
        cache.2 = suggestions.into();
        cache.3 = self.is_elevated;
        cache.2.clone()
    }
}
