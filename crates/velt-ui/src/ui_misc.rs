//! Memory-clean animation, collapsible groups, rolling text, page header and palette suggestion helpers for `VeltUi`.

use super::*;

impl VeltUi {
    pub fn motion_enabled(&self) -> bool {
        self.motion_enabled
    }

    #[cfg(test)]
    pub(crate) fn set_motion_enabled(&mut self, enabled: bool) {
        self.motion_enabled = enabled;
        if !enabled {
            self.palette_glider = Default::default();
            self.palette_progress = if self.palette_open { 1. } else { 0. };
            self.tab_fade = 1.0;
            self.settings_enter = 1.;
            self.paper_mark.settle();
            self.menu_progress = if self.context_menu.open { 1.0 } else { 0.0 };
            self.service_start_marks.clear();
            self.memory_scroll_width = None;
            self.process_motion.clear();
            self.proc_expand_anim = None;
            if self.port_expand_anim.take().is_some() {
                self.port_display_cache_key = None;
            }
            if self.users_motion.is_active() {
                self.users_motion = Default::default();
                self.users_flat_key = None;
            }
            #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
            {
                self.page_motion = None;
            }
            for entry in self.switch_anims.values_mut() {
                entry.tween.finish();
                entry.pos = entry.tween.value(Instant::now());
            }
            #[cfg(feature = "theme-switcher")]
            self.finish_theme_switch();
        }
    }

    /// Returns true if `paint()` just scheduled a rolling-digit, headline-swap,
    /// horizon-morph, startup-timeline, or performance-bar animation that needs
    /// the 60fps animation timer running.
    pub fn has_pending_animation(&self) -> bool {
        if self.motion_enabled
            && (self.palette_glider.pending()
                || self.palette_progress != if self.palette_open { 1. } else { 0. })
        {
            return true;
        }
        if self.service_progress_animating() {
            return true;
        }
        // Targets are determined during paint, after the input event. Wake the
        // timer even when no scroll, rolling number or live graph is active.
        if self.motion_enabled && !self.uses_left_nav() && !self.perf_compact {
            let moving = |x: Option<f32>, w: Option<f32>, target: (f32, f32)| {
                x.is_some_and(|v| v != target.0) || w.is_some_and(|v| v != target.1)
            };
            if self.paper_mark.pending()
                || moving(self.nav_glider_x, self.nav_glider_w, self.nav_glider_target)
                || moving(
                    self.filter_underline_x,
                    self.filter_underline_w,
                    self.filter_underline_target,
                )
                || moving(
                    self.perf_glider_x,
                    self.perf_glider_w,
                    self.perf_glider_target,
                )
                || self.settings_enter < 1.
                || self
                    .settings_glider_index
                    .is_some_and(|v| v != self.settings_category as f32)
            {
                return true;
            }
        }
        if self.tab_fade < 1.
            || !self.service_start_marks.is_empty()
            || self.process_motion.is_active()
        {
            return true;
        }
        if self.toast_clock.deadline.is_some()
            || !self.pending_alerts.is_empty() && self.status_toast.is_none()
        {
            return true;
        }
        #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
        if self.page_motion.is_some() {
            return true;
        }
        let now = Instant::now();
        if self
            .memory_scroll_width
            .is_some_and(|leg| leg.is_running(now))
        {
            return true;
        }
        if self
            .switch_anims
            .values()
            .any(|entry| entry.last_gen == self.switch_anim_gen && entry.tween.is_running(now))
        {
            return true;
        }
        #[cfg(feature = "theme-switcher")]
        if self.theme_switch.is_some() {
            return true;
        }
        #[cfg(feature = "theme-fluent")]
        if self.is_fluent() && (self.fluent.is_animating() || self.fluent.sort_chevron_moving(now))
        {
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
        if self.headline_swap.progress < 1. {
            return true;
        }
        if self.perf_body_anim < 0.998 {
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
        if self
            .segments
            .values()
            .any(|s| s.last_frame == self.switch_anim_gen && s.pending())
            || self.cleaning.pending()
            || self.users_motion.is_active()
            || self.proc_expand_anim.is_some()
            || self.port_expand_anim.is_some()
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
        self.cleaning.start(
            Instant::now(),
            self.memory_used_cells(),
            self.motion_enabled,
        );
    }

    /// Re-enable controls without a success message or history entry.
    pub fn cancel_memory_clean_animation(&mut self) {
        self.cleaning.cancel(Instant::now(), self.motion_enabled);
    }

    pub fn finish_memory_clean_animation(&mut self, freed_bytes: u64) {
        self.cleaning.finish(
            Instant::now(),
            self.memory_used_cells(),
            freed_bytes,
            self.motion_enabled,
        );
    }

    #[inline]
    pub(crate) fn frame_time(&self) -> Instant {
        // Input can arrive long after the last tick; injected frame clocks can be ahead.
        let now = Instant::now();
        self.last_tick.map_or(now, |t| t.max(now))
    }

    #[inline]
    pub(crate) fn animation_time(&self) -> Instant {
        self.last_tick.unwrap_or_else(Instant::now)
    }

    pub(crate) fn service_progress_animating(&self) -> bool {
        self.active_tab == ActiveTab::Services
            && self.service_progress_visible.get()
            && self.motion_enabled
            && !self.theme.high_contrast
            && !self.any_overlay_open()
    }

    pub(crate) fn draw_service_progress(&self, cx: f32, cy: f32, now: Instant) {
        self.service_progress_visible.set(true);
        let phase = if self.service_progress_animating() {
            let start = self.service_progress_epoch.get().unwrap_or(now);
            self.service_progress_epoch.set(Some(start));
            (now.saturating_duration_since(start).as_millis() % 800) as f32 / 800.0
        } else {
            0.0
        };
        components::widgets::draw_progress_ring(&self.painter, self.theme, cx, cy, phase);
    }

    pub(crate) fn start_process_table_frame(
        &mut self,
        viewport: Rect,
        scroll: f32,
        revealing: bool,
    ) {
        let stable_input = !viewport.contains(self.hover_pos.0, self.hover_pos.1)
            && !self.mouse_down
            && !self.list_scroll.dragging
            && (self.list_scroll.target - self.list_scroll.offset).abs() < 0.5
            && !self.any_overlay_open()
            && !revealing;
        self.process_motion.begin(
            viewport,
            scroll,
            self.theme.style(),
            self.animation_time(),
            self.motion_enabled,
            stable_input,
        );
    }

    pub(crate) fn trigger_process_disclosure_at(
        &mut self,
        parent: impl Fn(&ProcessListItem) -> bool,
        tree: bool,
        now: Instant,
    ) {
        if !self.motion_enabled {
            return;
        }
        let Some(i) = self.cached_proc_items.iter().position(parent) else {
            return;
        };
        let item = &self.cached_proc_items[i];
        let key = item.category_header.map_or(
            table_disclosure::ProcessBranchKey::Process(item.row.pid, item.row.create_time),
            |h| table_disclosure::ProcessBranchKey::Category(h.category as u8),
        );
        let open = !key.open(item);
        let previous = self
            .proc_expand_anim
            .as_ref()
            .filter(|d| d.key == key && d.open != open)
            .map(|d| d.motion);
        let mut ghosts = Vec::new();
        if !open {
            let end = key.children_end(&self.cached_proc_items, i, tree);
            ghosts.extend_from_slice(&self.cached_proc_items[i + 1..end]);
            if ghosts.is_empty() {
                return;
            }
        }
        let ease = motion::Ease::for_style(self.theme.style());
        self.proc_expand_anim = Some(table_disclosure::ProcessDisclosure {
            key,
            open,
            ghosts,
            motion: table_disclosure::Disclosure::new(open, previous, now, ease),
        });
        self.process_motion.suppress_reorder();
    }

    pub fn trigger_proc_group_expand(&mut self, pid: u32) {
        let tree = self
            .proc_cache_key
            .as_ref()
            .is_some_and(|k| k.1 == ViewMode::Pro && k.5);
        self.trigger_process_disclosure_at(
            |it| {
                it.category_header.is_none()
                    && !it.is_group_child
                    && it.row.pid == pid
                    && it.has_children
            },
            tree,
            Instant::now(),
        );
    }

    pub fn trigger_proc_cat_expand(&mut self, cat_idx: u8) {
        self.trigger_process_disclosure_at(
            |it| {
                it.category_header
                    .is_some_and(|h| h.category as u8 == cat_idx)
            },
            false,
            Instant::now(),
        );
    }

    pub(crate) fn process_disclosure_layout(
        &self,
        items: &[ProcessListItem],
        row_h: f32,
        state: &AppState,
    ) -> Option<table_disclosure::BranchLayout> {
        self.proc_expand_anim.as_ref()?.layout(
            items,
            row_h,
            state.mode == ViewMode::Pro && state.tree_view,
            self.animation_time(),
        )
    }

    pub(crate) fn table_hit_checkpoint(&self) -> (usize, usize, usize, usize) {
        (
            self.hit_regions.len(),
            self.dbl_regions.len(),
            self.rclick_regions.len(),
            self.context_titles.len(),
        )
    }

    pub(crate) fn discard_table_hits(&mut self, checkpoint: (usize, usize, usize, usize)) {
        self.hit_regions.truncate(checkpoint.0);
        self.dbl_regions.truncate(checkpoint.1);
        self.rclick_regions.truncate(checkpoint.2);
        self.context_titles.truncate(checkpoint.3);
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
        if !self.motion_enabled {
            fig.step(1.0);
        }
        let cur_vals = fig.cur;
        let from_vals = fig.from;
        let target_vals = fig.target;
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
            FontStyle::PaperReading | FontStyle::PaperReadingStrong => 28.0,
            FontStyle::Headline => 26.0,
            FontStyle::SubFigure | FontStyle::KpiValue => 22.0,
            _ => 16.0,
        };
        let clip_h = band_h.min(rect.h).max(12.0);
        let clip_y = rect.y + (rect.h - clip_h) * 0.5;
        // A short lift keeps the incoming reading legible even halfway through
        // a refresh. Never scroll through digits which were not sampled.
        let step = clip_h * 0.28;
        let mut cx = start_x;
        for (i, (bidx, ch)) in text.char_indices().enumerate() {
            if cx >= rect.x + rect.w + 2.0 {
                break;
            }
            if ch.is_ascii_digit() && i < char_count {
                let r = char_count - 1 - i;
                let d0 = from_vals[r] as usize;
                let d1 = target_vals[r] as usize;
                let frac = if d0 == d1 {
                    1.
                } else {
                    ((cur_vals[r] - from_vals[r]) / (target_vals[r] - from_vals[r])).clamp(0., 1.)
                };
                if frac < 0.004 {
                    self.painter.draw_text(
                        DIGITS[d0],
                        Rect::new(cx, rect.y, digit_w + 1.0, rect.h),
                        style,
                        TextAlign::Center,
                        color,
                    );
                } else if frac > 0.996 {
                    self.painter.draw_text(
                        DIGITS[d1],
                        Rect::new(cx, rect.y, digit_w + 1.0, rect.h),
                        style,
                        TextAlign::Center,
                        color,
                    );
                } else {
                    let _clip =
                        self.painter
                            .push_clip(Rect::new(cx - 1.0, clip_y, digit_w + 2.0, clip_h));
                    let (digit, offset) = if frac < 0.32 {
                        (d0, -frac / 0.32)
                    } else {
                        (d1, (1. - frac) / 0.68)
                    };
                    self.painter.draw_text(
                        DIGITS[digit],
                        Rect::new(cx, rect.y + offset * step, digit_w + 1.0, rect.h),
                        style,
                        TextAlign::Center,
                        &fade_color(*color, 1. - offset.abs() * 0.5),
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
        let prog = self.headline_swap.progress;
        if !self.motion_enabled || prog >= 1. {
            self.painter
                .draw_text(text, rect, style, TextAlign::Left, color);
            return;
        }
        // The new hit region belongs to the new instance from the very first frame.
        // Never put the outgoing process's name over the incoming process's action.
        let _clip = self.painter.push_clip(rect);
        let offset = 1. - motion::Ease::paper(prog);
        self.painter.draw_text(
            text,
            Rect::new(rect.x, rect.y + offset * 8., rect.w, rect.h),
            style,
            TextAlign::Left,
            &fade_color(*color, 1. - offset.abs() * 0.75),
        );
    }

    pub(crate) fn update_horizon_target(&mut self, values: &[f32], max_val: f32) {
        // History buckets represent seconds, not sampling ticks. A partial
        // history belongs at the right edge, not stretched across one minute.
        let denom = max_val.max(1e-3);
        self.horizon_target.fill(f32::NAN);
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
        // A gap is not an animation endpoint. Add/remove those points immediately,
        // and animate only the values measured on both sides of the transition.
        let mut changed = false;
        for (cur, &target) in self.horizon_curr.iter_mut().zip(&self.horizon_target) {
            if cur.is_finite() != target.is_finite() {
                *cur = target;
                changed = true;
            }
        }
        if changed {
            self.horizon_morph_rev = self.horizon_morph_rev.wrapping_add(1);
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

    /// A template is not a process search or a complete command. Keep editing
    /// on Enter, matching the instruction shown below the suggestions.
    fn palette_argument_hint(&self) -> Option<&'static str> {
        use velt_core::i18n::choose;
        let mut words = self
            .palette_input
            .trim_start()
            .splitn(2, char::is_whitespace);
        let head = words.next()?;
        let rest = words.next()?.trim();
        if head.eq_ignore_ascii_case("kill") {
            if !rest
                .strip_prefix(':')
                .is_some_and(|s| s.parse::<u16>().is_ok())
            {
                return Some(choose(
                    "输入端口号，例如 kill :8080",
                    "Enter a port, e.g. kill :8080",
                ));
            }
        } else if head.eq_ignore_ascii_case("lock") && rest.trim_matches('"').is_empty() {
            return Some(choose("输入要查询的文件路径", "Enter a file path"));
        } else if (head.eq_ignore_ascii_case("eco") || head.eq_ignore_ascii_case("trim"))
            && rest.is_empty()
        {
            return Some(choose("输入进程名或 PID", "Enter a process name or PID"));
        } else if head.eq_ignore_ascii_case("svc")
            && ["restart", "start", "stop"]
                .iter()
                .any(|op| rest.eq_ignore_ascii_case(op))
        {
            return Some(choose(
                "输入服务名称，例如 Spooler",
                "Enter a service name, e.g. Spooler",
            ));
        }
        None
    }

    fn enter_for_input(&self, has_results: bool) -> PaletteEnter {
        use velt_core::{PaletteCommand as Cmd, i18n::choose, parse_palette_command};
        if let Some(hint) = self.palette_argument_hint() {
            return PaletteEnter::Incomplete(hint);
        }
        let input = self.palette_input.trim();
        let hint = match parse_palette_command(input) {
            Cmd::Empty => return PaletteEnter::Idle,
            Cmd::KillPort(_) => choose(
                "按 Enter 查看端口占用，不会结束进程",
                "Press Enter to view port owners without stopping them",
            ),
            Cmd::FindLock(_) => choose(
                "按 Enter 查找占用文件的进程",
                "Press Enter to find processes using this file",
            ),
            Cmd::ServiceControl { .. } | Cmd::EcoMode(_) | Cmd::TrimMemory(_) => choose(
                "核对目标后，按 Enter 提交命令",
                "Check the target, then press Enter to submit",
            ),
            Cmd::FuzzyJump(_)
                if has_results
                    && !input.contains(char::is_whitespace)
                    && !input.starts_with(':') =>
            {
                return PaletteEnter::Fill;
            }
            Cmd::FuzzyJump(q) => {
                let lower = q.to_ascii_lowercase();
                if lower
                    .strip_prefix("pid ")
                    .is_some_and(|v| v.trim().parse::<u32>().is_ok())
                {
                    choose(
                        "按 Enter 查看进程详情",
                        "Press Enter to inspect the process",
                    )
                } else if lower.starts_with("tab ") || has_results {
                    choose("按 Enter 提交输入", "Press Enter to submit")
                } else {
                    choose(
                        "没有匹配的建议，按 Enter 在进程列表中搜索",
                        "No suggestions. Press Enter to search the process list",
                    )
                }
            }
            _ => choose("按 Enter 提交命令", "Press Enter to submit the command"),
        };
        PaletteEnter::Submit(hint)
    }

    pub fn palette_enter(&self, state: &AppState) -> PaletteEnter {
        self.palette_suggestions(state);
        self.palette_cache.borrow().enter
    }

    pub fn palette_suggestions(&self, state: &AppState) -> Arc<[(String, String, String)]> {
        use velt_core::i18n::choose;
        let mut cache = self.palette_cache.borrow_mut();
        // The default commands do not depend on the live process stream.
        let revision = if self.palette_input.trim().is_empty() {
            0
        } else {
            state.view_rev
        };
        if cache.revision == Some(revision)
            && cache.input == self.palette_input
            && cache.elevated == self.is_elevated
        {
            return cache.rows.clone();
        }
        let q = velt_core::to_lowercase_unicode(self.palette_input.trim());
        let i18n = velt_core::i18n::strings();
        let snav = &i18n.ui_nav;
        let items = [
            (snav.palette_kill_cmd, snav.palette_kill_desc, "kill :"),
            (
                choose("lock <路径>", "lock <path>"),
                snav.palette_lock_desc,
                "lock ",
            ),
            (
                choose("svc restart <服务名>", "svc restart <name>"),
                snav.palette_svc_desc,
                "svc restart ",
            ),
            (
                choose("eco <PID 或进程名>", "eco <pid|name>"),
                snav.palette_eco_desc,
                "eco ",
            ),
            (
                choose("trim <PID 或进程名>", "trim <pid|name>"),
                snav.palette_trim_desc,
                "trim ",
            ),
            ("clean mem", snav.palette_clean_gentle_desc, "clean mem"),
            (
                "clean mem deep",
                snav.palette_clean_deep_desc,
                "clean mem deep",
            ),
            ("flush dns", snav.palette_dns_desc, "flush dns"),
            ("theme dark", snav.palette_theme_dark_desc, "theme dark"),
            ("theme light", snav.palette_theme_light_desc, "theme light"),
            ("run", snav.palette_run_desc, "run"),
            (
                "restart explorer",
                snav.palette_restart_explorer_desc,
                "restart explorer",
            ),
            ("elevate", i18n.ui_settings.elevate_label, "elevate"),
            (
                snav.palette_tab_proc_cmd,
                snav.palette_tab_proc_desc,
                "tab processes",
            ),
            (
                snav.palette_tab_perf_cmd,
                snav.palette_tab_perf_desc,
                "tab performance",
            ),
            (
                snav.palette_tab_svc_cmd,
                snav.palette_tab_svc_desc,
                "tab services",
            ),
            (
                snav.palette_tab_users_cmd,
                snav.palette_tab_users_desc,
                "tab users",
            ),
            (
                snav.palette_tab_settings_cmd,
                snav.palette_tab_settings_desc,
                "tab settings",
            ),
            (
                "tab startup",
                choose("打开启动应用", "Open Startup apps"),
                "tab startup",
            ),
            (
                "tab hunter",
                choose("打开占用与端口", "Open Locks & ports"),
                "tab hunter",
            ),
        ];
        let matches = |text: &str| {
            if q.is_empty() {
                return true;
            }
            if text.is_ascii() {
                text.as_bytes()
                    .windows(q.len())
                    .any(|s| s.eq_ignore_ascii_case(q.as_bytes()))
            } else {
                velt_core::to_lowercase_unicode(text).contains(&q)
            }
        };
        let mut suggestions = items
            .into_iter()
            .filter(|(_, _, cmd)| !self.is_elevated || *cmd != "elevate")
            .filter(|(label, desc, cmd)| matches(cmd) || matches(label) || matches(desc))
            .take(8)
            .map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned()))
            .collect::<Vec<_>>();
        // Limit the results, not the set of searchable processes. Reuse a scratch
        // buffer so an unsuccessful ASCII search doesn't allocate once per PID.
        if !q.is_empty()
            && suggestions.len() < 8
            && let Some(snap) = &state.latest
        {
            let mut cmd = String::with_capacity(16);
            for p in snap.processes.iter().filter(|p| p.pid > 4) {
                cmd.clear();
                let _ = write!(cmd, "pid {}", p.pid);
                if cmd.contains(&q) || matches(&p.name) {
                    suggestions.push((p.name.clone(), format!("PID {}", p.pid), cmd.clone()));
                    if suggestions.len() == 8 {
                        break;
                    }
                }
            }
        }
        cache.revision = Some(revision);
        cache.input.clone_from(&self.palette_input);
        cache.enter = self.enter_for_input(!suggestions.is_empty());
        cache.rows = suggestions.into();
        cache.elevated = self.is_elevated;
        cache.rows.clone()
    }
}
