//! Header, update popup and window-control drawing for `VeltUi`.

use super::*;

impl VeltUi {
    #[inline(never)]
    pub(crate) fn draw_update_popup(&mut self) {
        let (is_avail, is_dl, is_ready, can_install, skipped, prerelease, asset_size) = match &self
            .update_status
        {
            UpdateStatus::Available {
                download_url,
                sha256sums_url,
                asset_size_bytes,
                prerelease,
                skipped,
                ..
            } => (
                true,
                false,
                false,
                download_url.is_some() && sha256sums_url.is_some(),
                *skipped,
                *prerelease,
                *asset_size_bytes,
            ),
            UpdateStatus::Downloading { .. } => (false, true, false, false, false, None, None),
            UpdateStatus::ReadyToRestart { .. } => (false, false, true, false, false, None, None),
            _ => return,
        };

        let t = self.theme;
        let w = 360.0_f32.min((self.width - 24.0).max(280.0));
        let h = 152.0_f32;
        let x = (self.width - w - 20.0).max(12.0);
        let y = (self.height - h - 20.0).max(12.0);
        let card = Rect::new(x, y, w, h);

        // Soft layered shadow for floating card elevation
        let shadow_alpha = if t.mode == ThemeMode::Dark {
            0.28
        } else {
            0.06
        };
        self.painter.fill_rounded_rect(
            Rect::new(x - 1.0, y + 6.0, w + 2.0, h + 2.0),
            14.0,
            &D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: shadow_alpha * 0.55,
            },
        );
        self.painter.fill_rounded_rect(
            Rect::new(x, y + 3.0, w, h + 1.0),
            13.0,
            &D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: shadow_alpha,
            },
        );
        self.painter.fill_rounded_rect(card, 12.0, &t.panel);
        self.painter.stroke_rounded_rect(card, 12.0, 1.0, &t.border);

        // Top-right close button (×)
        let close_r = Rect::new(x + w - 34.0, y + 12.0, 22.0, 22.0);
        let close_hov = close_r.contains(self.hover_pos.0, self.hover_pos.1);
        if close_hov {
            self.painter.fill_rounded_rect(close_r, 6.0, &t.nav_active);
        }
        let cx = close_r.x + close_r.w * 0.5;
        let cy = close_r.y + close_r.h * 0.5;
        let close_fg = if close_hov { t.text_1 } else { t.text_3 };
        self.painter
            .draw_line(cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0, 1.3, &close_fg);
        self.painter
            .draw_line(cx + 4.0, cy - 4.0, cx - 4.0, cy + 4.0, 1.3, &close_fg);
        self.push_hit(close_r, UiAction::DismissUpdatePopup);

        // Header: Velt 4-bar badge + Title + Subtitle
        let badge = Rect::new(x + 16.0, y + 14.0, 36.0, 36.0);
        self.draw_velt_four_bar_badge(badge);

        let snav = &velt_core::i18n::strings().ui_nav;
        let text_x = badge.x + badge.w + 12.0;
        let text_w = (close_r.x - text_x - 6.0).max(80.0);
        self.painter.draw_text(
            snav.update_new_version_title,
            Rect::new(text_x, y + 13.0, text_w, 20.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );

        let mut fmt_buf = std::mem::take(&mut self.fmt_buf);
        fmt_buf.clear();
        let latest_tag = match &self.update_status {
            UpdateStatus::Available { latest_tag, .. }
            | UpdateStatus::Downloading { latest_tag }
            | UpdateStatus::ReadyToRestart { latest_tag } => latest_tag.as_str(),
            _ => "",
        };
        let channel = if prerelease == Some(true) {
            snav.update_channel_beta
        } else {
            snav.update_channel_stable
        };
        let _ = write!(
            &mut fmt_buf,
            "v{} → {latest_tag} · {channel}",
            env!("CARGO_PKG_VERSION")
        );
        if let Some(bytes) = asset_size {
            let mb = bytes as f64 / (1024.0 * 1024.0);
            let _ = write!(&mut fmt_buf, " · {mb:.1} MB");
        }
        self.painter.draw_text(
            &fmt_buf,
            Rect::new(text_x, y + 34.0, text_w, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );

        // Body: 2-line summary
        let body_x = x + 16.0;
        let body_w = w - 32.0;
        let summary_str = match &self.update_status {
            UpdateStatus::Available { summary, .. } if !summary.trim().is_empty() => {
                summary.as_str()
            }
            UpdateStatus::Downloading { .. } => snav.update_note_downloading,
            UpdateStatus::ReadyToRestart { .. } => snav.update_note_ready,
            _ => snav.update_note_default,
        };
        let (line1, line2) = self.split_two_lines(summary_str, body_w, FontStyle::Small);
        self.painter.draw_text(
            line1,
            Rect::new(body_x, y + 62.0, body_w, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );
        if !line2.is_empty() {
            self.painter.draw_text(
                line2,
                Rect::new(body_x, y + 81.0, body_w, 18.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
        }
        self.fmt_buf = fmt_buf;

        // Footer actions
        let fy = y + h - 42.0;
        let log_r = Rect::new(x + 16.0, fy, 94.0, 28.0);
        let log_hov = log_r.contains(self.hover_pos.0, self.hover_pos.1);
        self.painter
            .fill_rounded_rect(log_r, 7.0, if log_hov { &t.nav_active } else { &t.panel });
        self.painter.stroke_rounded_rect(
            log_r,
            7.0,
            1.0,
            if log_hov { &t.border_strong } else { &t.border },
        );
        self.draw_doc_icon(log_r.x + 9.0, log_r.y + log_r.h * 0.5, &t.text_2);
        self.painter.draw_text(
            snav.update_btn_changelog,
            Rect::new(log_r.x + 22.0, log_r.y, log_r.w - 26.0, log_r.h),
            FontStyle::Small,
            TextAlign::Center,
            &t.text_1,
        );
        self.push_hit(log_r, UiAction::OpenReleasePage);

        if is_avail && !skipped {
            let skip_r = Rect::new(log_r.x + log_r.w + 10.0, fy, 84.0, 28.0);
            let skip_hov = skip_r.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.draw_text(
                snav.update_btn_skip,
                skip_r,
                FontStyle::Small,
                TextAlign::Left,
                if skip_hov { &t.text_1 } else { &t.text_3 },
            );
            self.push_hit(skip_r, UiAction::SkipUpdateVersion);
        }

        // Right primary action button
        let btn_w = 108.0;
        let btn_r = Rect::new(x + w - 16.0 - btn_w, fy - 1.0, btn_w, 30.0);
        if is_dl {
            self.painter.fill_rounded_rect(btn_r, 7.0, &t.subtle);
            self.painter.stroke_rounded_rect(btn_r, 7.0, 1.0, &t.border);
            self.painter.draw_text(
                snav.update_btn_downloading,
                btn_r,
                FontStyle::Small,
                TextAlign::Center,
                &t.text_3,
            );
        } else if is_ready {
            self.painter.fill_rounded_rect(btn_r, 7.0, &t.accent_soft);
            self.painter.draw_text(
                snav.update_btn_manual_install,
                btn_r,
                FontStyle::Small,
                TextAlign::Center,
                &t.accent,
            );
        } else {
            let btn_hov = btn_r.contains(self.hover_pos.0, self.hover_pos.1);
            let bg = if btn_hov {
                fade_color(t.ink, 0.88)
            } else {
                t.ink
            };
            self.painter.fill_rounded_rect(btn_r, 7.0, &bg);
            self.draw_download_icon(btn_r.x + 12.0, btn_r.y + btn_r.h * 0.5, &t.ink_inv);
            let (label, action) = if can_install {
                (snav.update_btn_update_now, UiAction::InstallUpdate)
            } else {
                (snav.update_btn_release_page, UiAction::OpenReleasePage)
            };
            self.painter.draw_text(
                label,
                Rect::new(btn_r.x + 24.0, btn_r.y, btn_r.w - 30.0, btn_r.h),
                FontStyle::Small,
                TextAlign::Center,
                &t.ink_inv,
            );
            self.push_hit(btn_r, action);
        }
    }

    pub(crate) fn split_two_lines<'a>(
        &self,
        text: &'a str,
        max_w: f32,
        style: FontStyle,
    ) -> (&'a str, &'a str) {
        if self.painter.measure_text_width(text, style) <= max_w {
            return (text, "");
        }
        if let Some(pos) = text.find(" · ") {
            let first = text[..pos].trim();
            let second = text[pos + " · ".len()..].trim();
            if !first.is_empty()
                && !second.is_empty()
                && self.painter.measure_text_width(first, style) <= max_w
            {
                return (first, second);
            }
        }
        let mut split_idx = text.len();
        for (idx, _) in text.char_indices().skip(1) {
            if self.painter.measure_text_width(&text[..idx], style) > max_w {
                break;
            }
            split_idx = idx;
        }
        if split_idx < text.len() {
            (&text[..split_idx], text[split_idx..].trim_start())
        } else {
            (text, "")
        }
    }

    #[inline(never)]
    pub(crate) fn draw_scrollbar(&mut self) {
        if self.active_tab == ActiveTab::MemoryCleaner {
            self.list_scroll.thumb = self.list_scroll.gutter_thumb();
            let target = self.list_scroll.thumb;
            if target.w == 0.0 {
                self.memory_scroll_width = None;
                return;
            }

            let hovered = self.list_scroll.dragging
                || (!self.any_overlay_open()
                    && target.contains(self.hover_pos.0, self.hover_pos.1));
            let wanted = if hovered { 8.0 } else { 3.0 };
            let width = if self.motion_enabled && !self.theme.high_contrast {
                let now = self.last_tick.unwrap_or_else(Instant::now);
                let ease = motion::Ease::for_style(self.theme.style());
                let duration = std::time::Duration::from_millis(120);
                let width = self
                    .memory_scroll_width
                    .get_or_insert_with(|| motion::Tween::new(3.0, 3.0, now, duration, ease));
                width.retarget(wanted, now, duration, ease);
                width.value(now)
            } else {
                self.memory_scroll_width = None;
                wanted
            };
            let rect = Rect::new(
                target.x + (target.w - width) * 0.5,
                target.y,
                width,
                target.h,
            );
            let mut color = self.theme.text_3;
            if !self.theme.high_contrast {
                color.a *= 0.44 + (width - 3.0) * 0.075;
            }
            self.painter.fill_rounded_rect(rect, width * 0.5, &color);
            return;
        }
        self.list_scroll
            .draw_scrollbar(&self.painter, self.theme, self.hover_pos);
    }

    pub(crate) fn draw_process_icon(&mut self, exe_path: &str, rect: Rect) {
        let t = self.theme;
        self.icon_key.clear();
        self.icon_key
            .extend(exe_path.chars().flat_map(char::to_lowercase));
        let pixels = if exe_path.is_empty() {
            Some(None)
        } else {
            self.icon_cache.get_cached_key(&self.icon_key)
        };
        match pixels {
            Some(Some(px)) => {
                self.painter.draw_icon(
                    &self.icon_key,
                    Some(px.as_ref()),
                    rect,
                    t.subtle,
                    t.border,
                    t.text_2,
                );
            }
            Some(None) => {
                self.painter
                    .draw_icon("", None, rect, t.subtle, t.border, t.text_2);
            }
            None => {
                if !self.pending_icon_set.contains(&self.icon_key) {
                    self.pending_icon_set.insert(self.icon_key.clone());
                    self.pending_icons.push(exe_path.to_owned());
                }
                self.painter
                    .draw_icon("", None, rect, t.subtle, t.border, t.text_2);
            }
        }
    }

    fn draw_paper_wordmark(&mut self, r: Rect, state: &AppState) -> Rect {
        let t = self.theme;
        // The Paper wordmark is part of the draggable caption, not a navigation button.
        let logo_x = r.x + if r.w >= 960.0 { 32.0 } else { 16.0 };
        let cy = r.y + r.h * 0.5;
        self.paper_mark.update(
            state
                .live_snapshot()
                .map(|snap| (snap.timestamp_ms, &snap.summary)),
            self.motion_enabled,
            self.frame_time(),
        );
        let (name, edition) = if edition_is_plus() {
            ("Velt+", "PLUS")
        } else {
            ("Velt", "LITE")
        };
        // Titlebar.tsx: 20 DIP mark, 8 gap, wordmark, 4 end padding + 6 gap.
        // Only the glyphs/pill track the text-size preference; the caption rail is fixed.
        let scale = self.painter.font_scale();
        let name_w = self.painter.measure_text_width(name, FontStyle::PaperBrand);
        let label = Rect::new(logo_x + 28., cy - 12., name_w.ceil() + 1., 24.);
        let badge_w = self
            .painter
            .measure_text_width(edition, FontStyle::PaperEdition)
            + 12. * scale;
        let badge_h = 14.4 * scale;
        let badge = Rect::new(label.x + name_w + 10., cy - badge_h / 2., badge_w, badge_h);
        let brand_r = Rect::new(logo_x, cy - 16., badge.x + badge.w - logo_x, 32.);
        for (i, (height, accent)) in self.paper_mark.bars().enumerate() {
            let bar = Rect::new(logo_x + 1.4 + 4.8 * i as f32, cy - 9.4, 2.8, 18.8);
            self.painter
                .fill_meter_bar(bar, height, &lerp_color(t.ink, t.accent, accent));
        }
        self.painter.draw_text(
            name,
            label,
            FontStyle::PaperBrand,
            TextAlign::Left,
            &t.text_1,
        );
        // The native edition is fixed at build time; this badge is not an edition switch.
        let (fill, ink) = if edition_is_plus() {
            (fade_color(t.accent, 0.14), t.accent)
        } else {
            (
                fade_color(
                    t.ink,
                    if t.mode == ThemeMode::Dark {
                        0.10
                    } else {
                        0.09
                    },
                ),
                t.text_3,
            )
        };
        self.painter.fill_rounded_rect(badge, 6. * scale, &fill);
        self.painter.draw_text(
            edition,
            Rect::new(badge.x, cy - 12., badge.w, 24.),
            FontStyle::PaperEdition,
            TextAlign::Center,
            &ink,
        );
        #[cfg(test)]
        self.header_control_rects.push(brand_r);
        brand_r
    }

    #[inline(never)]
    pub(crate) fn draw_header(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        #[cfg(test)]
        self.header_control_rects.clear();
        #[cfg(test)]
        self.sidebar_nav_rects.clear();

        // Seamless Sky Topbar background (flows directly into the Sky gradient below).
        self.painter.fill_rect(r, &t.sky_top);

        let snav = &velt_core::i18n::strings().ui_nav;
        if self.perf_compact {
            self.search_rect = Rect::default();
            self.search_text_rect = Rect::default();
            self.draw_outline_btn(
                Rect::new(r.x + r.w - 284.0, r.y + 10.0, 98.0, 28.0),
                snav.exit_compact,
                false,
                false,
                UiAction::TogglePerfCompact,
            );
            self.draw_window_controls(r);
            return;
        }

        let stacked = r.h > HEADER_H;
        let r = Rect::new(r.x, r.y, r.w, HEADER_H);
        let ctrl_h = 28.0;
        let ctrl_y = (r.y + (r.h - ctrl_h) * 0.5).round();

        let brand_r = self.draw_paper_wordmark(r, state);

        // 2. Right cluster matching Titlebar.tsx: [Search] [+] [Crosshair] | [Moon/Sun] [Gear] | [Pin - □ ×]
        let cap_w = 44.0 * 4.0;
        let sep_x = (r.x + r.w - cap_w - 6.0).round() + 0.5;
        let settings_r = Rect::new(sep_x - 6.0 - ctrl_h, ctrl_y, ctrl_h, ctrl_h);
        let theme_r = Rect::new(settings_r.x - 4.0 - ctrl_h, ctrl_y, ctrl_h, ctrl_h);
        let spy_r = Rect::new(theme_r.x - 10.0 - ctrl_h, ctrl_y, ctrl_h, ctrl_h);
        let run_r = Rect::new(spy_r.x - 4.0 - ctrl_h, ctrl_y, ctrl_h, ctrl_h);
        let compact_r = Rect::new(run_r.x - 6.0 - 78.0, ctrl_y, 78.0, ctrl_h);

        let show_compact = self.active_tab == ActiveTab::Performance
            && self.active_metric != PerfMetric::History
            && r.w >= 900.0;
        let show_spy = r.w >= 680.0;
        let show_run = r.w >= 650.0;
        let show_theme = r.w >= 620.0;

        let right_tools_left = if show_compact {
            compact_r.x
        } else if show_run {
            run_r.x
        } else if show_spy {
            spy_r.x
        } else if show_theme {
            theme_r.x
        } else {
            settings_r.x
        };

        // 3. Horizontal Primary Tab Strip with animated Glider pill.
        // Reserve room for search / commands on windows >= 600px.
        #[allow(unused_mut)]
        let mut primary_tabs: [(ActiveTab, SidebarIcon, &str); 8] = [
            (
                ActiveTab::Processes,
                SidebarIcon::Processes,
                snav.tab_processes,
            ),
            (
                ActiveTab::Performance,
                SidebarIcon::Performance,
                snav.tab_performance,
            ),
            (ActiveTab::Startup, SidebarIcon::Startup, snav.tab_startup),
            (ActiveTab::Users, SidebarIcon::Users, snav.tab_users),
            (
                ActiveTab::Services,
                SidebarIcon::Services,
                snav.tab_services,
            ),
            (ActiveTab::Hunter, SidebarIcon::Hunter, snav.tab_hunter),
            (
                ActiveTab::MemoryCleaner,
                SidebarIcon::MemoryCleaner,
                snav.tab_memory,
            ),
            (
                ActiveTab::Processes,
                SidebarIcon::Processes,
                snav.tab_processes,
            ),
        ];
        #[cfg(feature = "plus")]
        {
            primary_tabs[7] = (
                ActiveTab::Kernel,
                SidebarIcon::Kernel,
                if velt_core::i18n::is_en() {
                    "Kernel"
                } else {
                    "内核"
                },
            );
        }
        #[cfg(feature = "plus")]
        let primary_tab_count = 8usize;
        #[cfg(not(feature = "plus"))]
        let primary_tab_count = 7usize;
        let primary_tabs = &primary_tabs[..primary_tab_count];

        let nav_start_x = if stacked {
            12.
        } else {
            (brand_r.x + brand_r.w + 18.0).round()
        };
        let nav_y = if stacked {
            r.y + HEADER_H + 2.
        } else {
            ctrl_y - 2.
        };
        let min_search_reserve = if r.w >= 600.0 { 164.0 } else { 0.0 };
        let nav_max_right = if stacked {
            r.w - 12.
        } else {
            (right_tools_left - 8.0 - min_search_reserve).max(nav_start_x)
        };
        let nav_avail = (nav_max_right - nav_start_x).max(0.0);

        let mut tab_rects = [Rect::default(); 8];
        let mut cursor_x = nav_start_x;
        let mut text_total_w = 0.0_f32;
        let tab_pad_x = if nav_avail < 520.0 { 7.0 } else { 12.0 };
        let tab_gap = if nav_avail < 520.0 { 2.0 } else { 3.0 };
        for (i, &(_, _, label)) in primary_tabs.iter().enumerate() {
            let tw = self
                .painter
                .measure_text_width(label, FontStyle::BodyMedium)
                .ceil();
            let w = (tw + tab_pad_x * 2.0).max(34.0);
            tab_rects[i] = Rect::new(cursor_x, nav_y, w, ctrl_h + 4.0);
            cursor_x += w + tab_gap;
            text_total_w = cursor_x - nav_start_x - tab_gap;
        }
        let icon_only_tabs = text_total_w > nav_avail;
        if icon_only_tabs {
            let icon_gap = 2.0;
            let icon_count = primary_tabs.len() as f32;
            let icon_w = ((nav_avail - icon_gap * (icon_count - 1.0)) / icon_count)
                .floor()
                .clamp(20.0, 28.0);
            cursor_x = nav_start_x;
            for tr in &mut tab_rects {
                *tr = Rect::new(cursor_x.round(), nav_y + 2., icon_w, ctrl_h);
                cursor_x += icon_w + icon_gap;
            }
        }

        // Animated Glider pill behind the active primary tab.
        if let Some(active_idx) = primary_tabs
            .iter()
            .position(|(tab, _, _)| *tab == self.active_tab)
        {
            let target = tab_rects[active_idx];
            self.nav_glider_target = (target.x, target.w);
            if !self.motion_enabled {
                self.nav_glider_x = Some(target.x);
                self.nav_glider_w = Some(target.w);
            }
            let gx = *self.nav_glider_x.get_or_insert(target.x);
            let gw = *self.nav_glider_w.get_or_insert(target.w);
            let glider_r = Rect::new(gx.round(), target.y, gw.round(), target.h);
            self.painter.draw_shadow_rounded_rect(glider_r, 8.0, 0.32);
            self.painter.fill_rounded_rect(glider_r, 8.0, &t.raised);
            self.painter
                .stroke_rounded_rect(glider_r, 8.0, 1.0, &t.border);
        }

        let mut nav_end_x = nav_start_x;
        for (i, &(tab, icon, label)) in primary_tabs.iter().enumerate() {
            let tr = tab_rects[i];
            let active = self.active_tab == tab;
            let hovered = !self.any_overlay_open()
                && !self.col_menu_open
                && tr.contains(self.hover_pos.0, self.hover_pos.1);
            if !active && hovered {
                self.painter
                    .fill_rounded_rect(tr, 8.0, &fade_color(t.raised, 0.55));
            }
            let fg_col = if active || hovered {
                t.text_1
            } else {
                t.text_2
            };
            if icon_only_tabs {
                let icon_sz = 15.0_f32.min(tr.w - 4.0).max(12.0);
                let ir = Rect::new(
                    (tr.x + (tr.w - icon_sz) * 0.5).round(),
                    (tr.y + (tr.h - icon_sz) * 0.5).round(),
                    icon_sz,
                    icon_sz,
                );
                self.painter
                    .draw_sidebar_icon(icon, ir, if active { t.accent } else { fg_col });
            } else {
                let hint = state.ctrl_frozen;
                let label_rect = if hint {
                    Rect::new(tr.x, tr.y, tr.w, 21.0)
                } else {
                    tr
                };
                self.painter.draw_text(
                    label,
                    label_rect,
                    if active {
                        FontStyle::BodyMedium
                    } else {
                        FontStyle::Body
                    },
                    TextAlign::Center,
                    &fg_col,
                );
                if hint {
                    let key = ["1", "2", "3", "4", "5", "6", "7", "8"][i];
                    self.painter.draw_text(
                        key,
                        Rect::new(tr.x, tr.y + 17.0, tr.w, 15.0),
                        FontStyle::Small,
                        TextAlign::Center,
                        &t.text_3,
                    );
                }
            }
            self.push_hit(tr, UiAction::SelectTab(tab));
            #[cfg(test)]
            {
                self.sidebar_nav_rects.push((tab, tr, tr));
                self.header_control_rects.push(tr);
            }
            nav_end_x = tr.x + tr.w;
        }

        // 4. Right utility buttons matching Titlebar.tsx: borderless IconBtns (no static outline boxes)
        if show_compact {
            let chov =
                !self.any_overlay_open() && compact_r.contains(self.hover_pos.0, self.hover_pos.1);
            if chov {
                self.painter
                    .fill_rounded_rect(compact_r, 8.0, &fade_color(t.ink, 0.06));
            }
            self.painter.draw_text(
                snav.enter_compact,
                compact_r,
                FontStyle::Small,
                TextAlign::Center,
                &if chov { t.text_1 } else { t.text_2 },
            );
            self.push_hit(compact_r, UiAction::TogglePerfCompact);
            #[cfg(test)]
            self.header_control_rects.push(compact_r);
        }
        if show_spy {
            let spy_hov =
                !self.any_overlay_open() && spy_r.contains(self.hover_pos.0, self.hover_pos.1);
            if self.window_spy_active || spy_hov {
                self.painter.fill_rounded_rect(
                    spy_r,
                    8.0,
                    &fade_color(t.ink, if self.window_spy_active { 0.10 } else { 0.06 }),
                );
            }
            let cx = (spy_r.x + spy_r.w * 0.5).round();
            let cy = (spy_r.y + spy_r.h * 0.5).round();
            let icon_col = if self.window_spy_active {
                t.accent
            } else if spy_hov {
                t.text_1
            } else {
                t.text_2
            };
            self.painter.stroke_circle(cx, cy, 5.0, 1.25, &icon_col);
            self.painter
                .draw_line(cx - 7.5, cy, cx - 3.2, cy, 1.2, &icon_col);
            self.painter
                .draw_line(cx + 3.2, cy, cx + 7.5, cy, 1.2, &icon_col);
            self.painter
                .draw_line(cx, cy - 7.5, cx, cy - 3.2, 1.2, &icon_col);
            self.painter
                .draw_line(cx, cy + 3.2, cx, cy + 7.5, 1.2, &icon_col);
            if self.window_spy_active {
                self.painter.fill_circle(cx, cy, 1.8, &t.accent);
            }
            self.push_hit(spy_r, UiAction::StartWindowSpy);
            #[cfg(test)]
            self.header_control_rects.push(spy_r);
        }
        if show_spy && show_theme {
            // Subtle vertical hairline divider between [+, Crosshair] and [Theme, Settings] (Titlebar.tsx)
            let div_x = (theme_r.x - 5.0).round() + 0.5;
            self.painter.draw_line(
                div_x,
                ctrl_y + 7.0,
                div_x,
                ctrl_y + ctrl_h - 7.0,
                1.0,
                &t.border,
            );
        }
        if show_run {
            let run_hov =
                !self.any_overlay_open() && run_r.contains(self.hover_pos.0, self.hover_pos.1);
            if run_hov {
                self.painter
                    .fill_rounded_rect(run_r, 8.0, &fade_color(t.ink, 0.06));
            }
            let cx = (run_r.x + run_r.w * 0.5).round();
            let cy = (run_r.y + run_r.h * 0.5).round();
            let col = if run_hov { t.text_1 } else { t.text_2 };
            self.painter
                .draw_line(cx - 5.0, cy, cx + 5.0, cy, 1.35, &col);
            self.painter
                .draw_line(cx, cy - 5.0, cx, cy + 5.0, 1.35, &col);
            self.push_hit(run_r, UiAction::OpenRunModal);
            #[cfg(test)]
            self.header_control_rects.push(run_r);
        }
        if show_theme {
            let theme_hov =
                !self.any_overlay_open() && theme_r.contains(self.hover_pos.0, self.hover_pos.1);
            if theme_hov {
                self.painter.fill_rounded_rect(theme_r, 8.0, &t.raised);
                self.painter
                    .stroke_rounded_rect(theme_r, 8.0, 1.0, &t.border);
            }
            let cx = (theme_r.x + theme_r.w * 0.5).round();
            let cy = (theme_r.y + theme_r.h * 0.5).round();
            let col = if theme_hov { t.text_1 } else { t.text_2 };
            if t.mode == ThemeMode::Dark {
                // Sun icon in dark mode (click to switch to Light)
                self.painter.stroke_circle(cx, cy, 3.6, 1.3, &col);
                for (dx, dy) in [
                    (0.0, -6.5),
                    (0.0, 6.5),
                    (-6.5, 0.0),
                    (6.5, 0.0),
                    (-4.6, -4.6),
                    (4.6, 4.6),
                    (-4.6, 4.6),
                    (4.6, -4.6),
                ] {
                    self.painter.draw_line(
                        cx + dx * 0.78,
                        cy + dy * 0.78,
                        cx + dx,
                        cy + dy,
                        1.2,
                        &col,
                    );
                }
            } else {
                // Crisp vector crescent moon (outer arc + inner concave arc, no circle-mask hack)
                let pts: [(f32, f32); 15] = [
                    (0.5, -5.4),
                    (-2.3, -4.9),
                    (-4.5, -3.1),
                    (-5.4, -0.4),
                    (-4.9, 2.5),
                    (-3.0, 4.6),
                    (-0.2, 5.4),
                    (2.6, 4.8),
                    (4.7, 3.0),
                    (5.3, 1.5),
                    (3.1, 2.2),
                    (0.8, 1.5),
                    (-0.8, -0.3),
                    (-1.1, -2.6),
                    (0.5, -5.4),
                ];
                for seg in pts.windows(2) {
                    self.painter.draw_line(
                        cx + seg[0].0,
                        cy + seg[0].1,
                        cx + seg[1].0,
                        cy + seg[1].1,
                        1.35,
                        &col,
                    );
                }
            }
            self.push_hit(theme_r, UiAction::SetThemeDark(t.mode == ThemeMode::Light));
            #[cfg(test)]
            self.header_control_rects.push(theme_r);
        }
        // Settings gear button
        {
            let active = self.active_tab == ActiveTab::Settings;
            let set_hov =
                !self.any_overlay_open() && settings_r.contains(self.hover_pos.0, self.hover_pos.1);
            if active {
                self.painter.draw_shadow_rounded_rect(settings_r, 8.0, 0.30);
                self.painter.fill_rounded_rect(settings_r, 8.0, &t.raised);
                self.painter
                    .stroke_rounded_rect(settings_r, 8.0, 1.0, &t.border);
            } else if set_hov {
                self.painter
                    .fill_rounded_rect(settings_r, 8.0, &fade_color(t.raised, 0.65));
            }
            let icon_col = if active {
                t.accent
            } else if set_hov {
                t.text_1
            } else {
                t.text_2
            };
            self.painter.draw_sidebar_icon(
                SidebarIcon::Settings,
                Rect::new(settings_r.x + 6.0, settings_r.y + 6.0, 16.0, 16.0),
                icon_col,
            );
            self.push_hit(settings_r, UiAction::SelectTab(ActiveTab::Settings));
            #[cfg(test)]
            {
                self.sidebar_nav_rects
                    .push((ActiveTab::Settings, settings_r, settings_r));
                self.header_control_rects.push(settings_r);
            }
        }

        self.painter
            .draw_line(sep_x, r.y + 16.0, sep_x, r.y + 32.0, 1.0, &t.border_strong);
        self.draw_window_controls(r);

        // 5. Adaptive Search Pill + LivePulse in remaining gap between Nav Strip and Right Tools.
        let mut gap_left = if stacked {
            brand_r.x + brand_r.w + 12.
        } else {
            nav_end_x + 10.0
        };
        let gap_right = right_tools_left - 8.0;
        let gap_avail = (gap_right - gap_left).max(0.0);

        // Optional LivePulse pill on non-Processes pages when plenty of space exists.
        if self.active_tab != ActiveTab::Processes && r.w >= 1240. && gap_avail >= 260.0 {
            let stat_w = 104.0;
            let stat_r = Rect::new(gap_left, ctrl_y, stat_w, ctrl_h);
            let stat_hov =
                !self.any_overlay_open() && stat_r.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.fill_rounded_rect(
                stat_r,
                8.0,
                &if stat_hov {
                    t.raised
                } else {
                    fade_color(t.raised, 0.55)
                },
            );
            self.painter
                .stroke_rounded_rect(stat_r, 8.0, 1.0, &t.border);
            let dot_c = if state.paused { t.amber } else { t.accent };
            self.painter
                .fill_circle(stat_r.x + 10.0, stat_r.y + stat_r.h * 0.5, 3.0, &dot_c);
            let stat_text = if let Some(snap) = state.live_snapshot() {
                let s = &snap.summary;
                if let Some(cpu) = s.cpu_rate() {
                    format_text(
                        &mut self.fmt_buf,
                        format_args!(
                            "{:>2.0}% · {:>4.1}G",
                            Fixed::new(cpu),
                            Fixed::new(s.memory_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0))
                        ),
                    )
                } else {
                    format_text(
                        &mut self.fmt_buf,
                        format_args!(
                            "— · {:>4.1}G",
                            Fixed::new(s.memory_used_bytes as f64 / (1024.0 * 1024.0 * 1024.0))
                        ),
                    )
                }
            } else {
                "—% · —.-G"
            };
            self.painter.draw_text(
                stat_text,
                Rect::new(stat_r.x + 18.0, stat_r.y, stat_r.w - 22.0, stat_r.h),
                FontStyle::SmallMono,
                TextAlign::Left,
                &if stat_hov { t.text_1 } else { t.text_2 },
            );
            self.push_hit(stat_r, UiAction::SelectTab(ActiveTab::Processes));
            #[cfg(test)]
            self.header_control_rects.push(stat_r);
            gap_left += stat_w + 8.0;
        }

        let search_avail = (gap_right - gap_left).max(0.0);
        if self.active_tab == ActiveTab::Users {
            self.search_rect = Rect::default();
            self.search_text_rect = Rect::default();
            let command_w = self.palette_shortcut_width();
            if search_avail >= command_w {
                let command = Rect::new(gap_right - command_w, ctrl_y + 2.0, command_w, 24.0);
                self.draw_palette_shortcut(command);
                #[cfg(test)]
                self.header_control_rects.push(command);
            }
            return;
        }
        if search_avail >= 96.0 {
            let search_focused = self.is_input_focused(FocusedInput::Search);
            let max_w = if search_focused { 260.0 } else { 220.0 };
            let search_w = search_avail.min(max_w);
            let search_x = (gap_right - search_w).round();
            let search_r = Rect::new(search_x, ctrl_y, search_w, ctrl_h);
            self.search_rect = search_r;
            self.text_input_rects.push(search_r);

            self.painter.fill_rounded_rect(
                search_r,
                8.0,
                &if search_focused {
                    t.raised
                } else {
                    fade_color(t.raised, 0.68)
                },
            );
            self.painter.stroke_rounded_rect(
                search_r,
                8.0,
                1.0,
                &if search_focused { t.focus } else { t.border },
            );

            let has_query = !state.search_query.is_empty();
            let pal_w = self.palette_shortcut_width();
            let show_palette = search_r.w >= 116.;
            let pal_btn_r = Rect::new(
                search_r.x + search_r.w - 6. - if show_palette { pal_w } else { 0. },
                search_r.y + 5.,
                pal_w,
                18.,
            );
            if show_palette {
                self.draw_palette_shortcut(pal_btn_r);
            }
            let text_right_pad =
                search_r.x + search_r.w - pal_btn_r.x + if has_query { 24. } else { 6. };
            let mut placeholder = match self.active_tab {
                ActiveTab::Processes => snav.search_processes_placeholder,
                ActiveTab::Hunter => snav.search_hunter_placeholder,
                ActiveTab::Services => snav.search_services_placeholder,
                _ => snav.search_default_placeholder,
            };
            let text_inset = if search_r.w - text_right_pad >= 76.0 {
                let cx = search_r.x + 13.0;
                let cy = search_r.y + 13.0;
                self.painter.stroke_circle(cx, cy, 4.0, 1.2, &t.text_3);
                self.painter
                    .draw_line(cx + 2.8, cy + 2.8, cx + 5.5, cy + 5.5, 1.2, &t.text_3);
                26.0
            } else {
                10.0
            };
            let search_inner = Rect::new(
                search_r.x + text_inset,
                search_r.y,
                (search_r.w - text_inset - text_right_pad).max(0.0),
                search_r.h,
            );
            if !has_query
                && self
                    .painter
                    .measure_text_width(placeholder, FontStyle::Small)
                    > search_inner.w - 2.0
            {
                let en = velt_core::i18n::is_en();
                placeholder = match (en, self.active_tab, search_inner.w >= 100.0) {
                    (true, ActiveTab::Processes, true) => "Name or PID",
                    (false, ActiveTab::Processes, true) => "搜索进程或 PID",
                    (true, _, _) => "Search",
                    (false, _, _) => "搜索",
                };
            }
            self.search_text_rect = search_inner;
            self.sync_search_caret_bounds(&state.search_query);
            let focus_w = if has_query {
                (pal_btn_r.x - 24.0 - search_r.x).max(0.0)
            } else {
                (pal_btn_r.x - 2.0 - search_r.x).max(0.0)
            };
            let focus_r = Rect::new(search_r.x, search_r.y, focus_w, search_r.h);
            self.register_text_input_layout(
                InputSlot::Search,
                focus_r,
                search_inner,
                FontStyle::Small,
            );
            self.draw_input_text(
                InputSlot::Search,
                &state.search_query,
                placeholder,
                search_inner,
                FontStyle::Small,
                search_focused,
                1.0,
            );
            self.push_hit(focus_r, UiAction::FocusSearch);
            if has_query {
                let clear_r = Rect::new(pal_btn_r.x - 22.0, search_r.y + 5.0, 18.0, 18.0);
                widgets::draw_close_icon_btn(
                    &self.painter,
                    &t,
                    self.hover_pos,
                    self.mouse_down,
                    !self.any_overlay_open() && !self.col_menu_open,
                    &mut self.hit_regions,
                    clear_r,
                    widgets::CloseBtnStyle::Pill,
                    UiAction::ClearSearch,
                );
            }
            #[cfg(test)]
            self.header_control_rects.push(search_r);
        } else {
            self.search_rect = Rect::default();
            self.search_text_rect = Rect::default();
        }
    }

    fn palette_shortcut_width(&self) -> f32 {
        (self
            .painter
            .measure_text_width("Ctrl+K", FontStyle::SmallMono)
            .ceil()
            + 10.0)
            .max(46.0)
    }

    fn draw_palette_shortcut(&mut self, r: Rect) {
        let t = self.theme;
        let hovered = !self.any_overlay_open()
            && !self.col_menu_open
            && r.contains(self.hover_pos.0, self.hover_pos.1);
        self.painter
            .fill_rounded_rect(r, 5.0, &if hovered { t.hover } else { t.subtle });
        self.painter.stroke_rounded_rect(r, 5.0, 1.0, &t.border);
        self.painter.draw_text(
            "Ctrl+K",
            r,
            FontStyle::SmallMono,
            TextAlign::Center,
            &if hovered { t.text_1 } else { t.text_3 },
        );
        self.push_hit(r, UiAction::OpenPalette);
    }

    #[inline(never)]
    pub(crate) fn draw_window_controls(&mut self, r: Rect) {
        let t = self.theme;
        let cap_x = r.x + r.w - 176.0;
        let pin_r = Rect::new(cap_x, r.y, 44.0, r.h - 1.0);
        let pin_hovered =
            !self.any_overlay_open() && pin_r.contains(self.hover_pos.0, self.hover_pos.1);
        if self.always_on_top {
            let pill_r = Rect::new(pin_r.x + 7.0, pin_r.y + 8.0, 30.0, pin_r.h - 16.0);
            self.painter.fill_rounded_rect(pill_r, 6.0, &t.accent_soft);
        } else if pin_hovered {
            self.painter.fill_rect(pin_r, &t.hover);
        }
        let px = (pin_r.x + pin_r.w * 0.5).round();
        let py = (pin_r.y + pin_r.h * 0.5).round();
        let pin_col = if self.always_on_top {
            t.accent
        } else if pin_hovered {
            t.text_1
        } else {
            t.text_2
        };
        let segments = if self.always_on_top {
            &[
                [-4.0, -5.5, 4.0, -5.5, 1.4],
                [-2.5, -5.5, -3.0, -0.5, 1.3],
                [2.5, -5.5, 3.0, -0.5, 1.3],
                [-5.0, -0.5, 5.0, -0.5, 1.4],
                [0.0, -0.5, 0.0, 6.5, 1.5],
            ]
        } else {
            &[
                [-0.5, -6.0, 5.0, -0.5, 1.3],
                [-1.5, -4.5, -4.0, -0.5, 1.2],
                [3.5, 0.5, -0.5, 3.0, 1.2],
                [-5.5, -1.5, 0.5, 4.5, 1.3],
                [-2.5, 1.5, -6.5, 5.5, 1.4],
            ]
        };
        for &[x0, y0, x1, y1, width] in segments {
            self.painter
                .draw_line(px + x0, py + y0, px + x1, py + y1, width, &pin_col);
        }
        self.push_hit(pin_r, UiAction::ToggleAlwaysOnTop);
        #[cfg(test)]
        self.header_control_rects.push(pin_r);

        let max_glyph = if self.is_maximized { "❐" } else { "☐" };
        let caps = [
            ("─", UiAction::WinMinimize, false),
            (max_glyph, UiAction::WinMaximize, false),
            ("✕", UiAction::WinClose, true),
        ];
        for (i, (glyph, action, is_close)) in caps.into_iter().enumerate() {
            let cr = Rect::new(cap_x + (i + 1) as f32 * 44.0, r.y, 44.0, r.h - 1.0);
            let hovered =
                !self.any_overlay_open() && cr.contains(self.hover_pos.0, self.hover_pos.1);
            if hovered {
                self.painter
                    .fill_rect(cr, &if is_close { t.danger } else { t.hover });
            }
            self.painter.draw_text(
                glyph,
                cr,
                FontStyle::Small,
                TextAlign::Center,
                &if hovered && is_close {
                    t.ink_inv
                } else {
                    t.text_2
                },
            );
            self.push_hit(cr, action);
            #[cfg(test)]
            self.header_control_rects.push(cr);
        }
    }
}
