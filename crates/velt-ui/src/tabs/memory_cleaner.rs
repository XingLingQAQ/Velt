//! Memory cleaner tab.

use crate::painter::{FontStyle, Rect, TextAlign};
use crate::*;
use velt_core::{MemoryCleanTargets, format_unix_local_into, write_freed_bytes};
use velt_state::AppState;

impl VeltUi {
    #[inline(never)]
    pub(crate) fn draw_memory_cleaner_tab(&mut self, r: Rect, _state: &AppState) {
        let t = self.theme;
        let mut text = std::mem::take(&mut self.fmt_buf);
        text.clear();
        if let Some(hotkey) = self.memory_clean_hotkey {
            let _ = write!(
                text,
                "{}{hotkey}",
                velt_core::i18n::strings().ui_memory.hotkey_prefix
            );
        }
        let ms = &velt_core::i18n::strings().ui_memory;
        let is_en = velt_core::i18n::current_lang() == velt_core::i18n::ResolvedLang::EnUs;
        let body = self.draw_page_header(r, ms.title, ms.subtitle, &text);
        self.list_scroll.viewport = body;
        let log_rows = self.mem_clean_logs.len().max(1);
        let log_card_h = (log_rows as f32 * 40.0 + 8.0).max(56.0);
        let total_content_h = 18.0
            + 166.0
            + 20.0
            + 22.0
            + 3.0 * (66.0 + 10.0)
            + 12.0
            + 22.0
            + 116.0
            + 22.0
            + 22.0
            + log_card_h
            + 24.0;
        self.list_scroll.content_h = total_content_h.max(body.h);
        self.clamp_list_scroll(body.h, self.list_scroll.content_h);

        let pw = (body.w - 64.0)
            .clamp(540.0, 820.0)
            .min(body.w - 32.0)
            .max(280.0);
        let px = (body.x + (body.w - pw) * 0.5).floor();
        let mut y = (body.y + 18.0 - self.list_scroll.offset).round();

        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(body);

        let ov = self.memory_overview;
        let phys_pct = if ov.phys_total_bytes > 0 {
            (ov.phys_used_bytes as f32 / ov.phys_total_bytes as f32) * 100.0
        } else {
            0.0
        };
        let commit_pct = if ov.commit_limit_bytes > 0 {
            (ov.commit_total_bytes as f32 / ov.commit_limit_bytes as f32) * 100.0
        } else {
            0.0
        };

        // Top 3-column overview card
        let ov_card_h = 166.0;
        let ov_card = Rect::new(px, y, pw, ov_card_h);
        widgets::draw_card_frame(&self.painter, ov_card, 10.0, t.panel, t.border);

        let inner_w = (pw - 32.0).max(360.0);
        let c1_w = (inner_w * 0.38).round();
        let c2_w = (inner_w * 0.32).round();
        let c3_w = (inner_w - c1_w - c2_w).max(120.0);
        // Col 1: Physical Memory
        let c1 = Rect::new(px + 16.0, y + 14.0, c1_w - 14.0, 92.0);
        self.painter.draw_text(
            ms.card_physical,
            Rect::new(c1.x, c1.y, c1.w, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            format_text(
                &mut text,
                format_args!("{phys_pct:.1}%", phys_pct = Fixed::new(phys_pct)),
            ),
            Rect::new(c1.x, c1.y + 20.0, c1.w, 26.0),
            FontStyle::KpiValue,
            TextAlign::Left,
            &t.text_1,
        );
        self.draw_clean_progress_bar(c1.x, c1.y + 52.0, c1.w, 5.0, phys_pct);
        text.clear();
        text.push_str(ms.used_prefix);
        write_freed_bytes(&mut text, ov.phys_used_bytes);
        text.push_str(" / ");
        write_freed_bytes(&mut text, ov.phys_total_bytes);
        text.push_str(ms.avail_mid);
        write_freed_bytes(&mut text, ov.phys_avail_bytes);
        self.painter.draw_text(
            &text,
            Rect::new(c1.x, c1.y + 64.0, c1.w, 16.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_2,
        );

        // Col 2: Commit / Page File
        let c2 = Rect::new(px + 16.0 + c1_w, y + 14.0, c2_w - 14.0, 92.0);
        self.painter.draw_line(
            c2.x - 8.0,
            c2.y + 4.0,
            c2.x - 8.0,
            c2.y + 80.0,
            1.0,
            &t.border,
        );
        self.painter.draw_text(
            ms.card_commit,
            Rect::new(c2.x, c2.y, c2.w, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            format_text(
                &mut text,
                format_args!("{commit_pct:.1}%", commit_pct = Fixed::new(commit_pct)),
            ),
            Rect::new(c2.x, c2.y + 20.0, c2.w, 26.0),
            FontStyle::KpiValue,
            TextAlign::Left,
            &t.text_1,
        );
        self.draw_clean_progress_bar(c2.x, c2.y + 52.0, c2.w, 5.0, commit_pct);
        text.clear();
        text.push_str(ms.committed_prefix);
        write_freed_bytes(&mut text, ov.commit_total_bytes);
        text.push_str(" / ");
        write_freed_bytes(&mut text, ov.commit_limit_bytes);
        self.painter.draw_text(
            &text,
            Rect::new(c2.x, c2.y + 64.0, c2.w, 16.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_2,
        );

        // Col 3: System Cache & Kernel Pool
        let c3 = Rect::new(px + 16.0 + c1_w + c2_w, y + 14.0, c3_w - 8.0, 92.0);
        self.painter.draw_line(
            c3.x - 8.0,
            c3.y + 4.0,
            c3.x - 8.0,
            c3.y + 80.0,
            1.0,
            &t.border,
        );
        self.painter.draw_text(
            ms.card_cache_pool,
            Rect::new(c3.x, c3.y, c3.w, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        text.clear();
        text.push_str(ms.file_cache_prefix);
        write_freed_bytes(&mut text, ov.system_cache_bytes);
        self.painter.draw_text(
            &text,
            Rect::new(c3.x, c3.y + 24.0, c3.w, 18.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        text.clear();
        text.push_str(ms.paged_pool_prefix);
        write_freed_bytes(&mut text, ov.kernel_paged_bytes);
        self.painter.draw_text(
            &text,
            Rect::new(c3.x, c3.y + 46.0, c3.w, 16.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_2,
        );
        text.clear();
        text.push_str(ms.nonpaged_pool_prefix);
        write_freed_bytes(&mut text, ov.kernel_nonpaged_bytes);
        self.painter.draw_text(
            &text,
            Rect::new(c3.x, c3.y + 64.0, c3.w, 16.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_2,
        );

        // Overview Card Footer Action Bar (primary action + stats)
        let bar_y = y + 112.0;
        self.painter
            .draw_line(px, bar_y + 0.5, px + pw, bar_y + 0.5, 1.0, &t.border);
        let btn_y = bar_y + 12.0;
        self.draw_primary_btn(
            Rect::new(px + 16.0, btn_y, 112.0, 30.0),
            ms.btn_clean_now,
            UiAction::CleanMemoryCustom,
        );
        let gentle_on = self.mem_targets == MemoryCleanTargets::gentle();
        let deep_on = self.mem_targets == MemoryCleanTargets::deep();
        let ws_only = self.mem_targets
            == MemoryCleanTargets {
                working_sets: true,
                low_priority_standby: false,
                standby_list: false,
                system_file_cache: false,
                modified_page_list: false,
                combine_pages: false,
            };

        text.clear();
        text.push_str(ms.last_freed_prefix);
        if let Some(bytes) = self.mem_last_freed_bytes {
            write_freed_bytes(&mut text, bytes);
        } else {
            text.push('—');
        }
        text.push_str(ms.session_total_mid);
        write_freed_bytes(&mut text, self.mem_session_freed_bytes);
        self.painter.draw_text(
            &text,
            Rect::new(px + 140.0, btn_y, (pw - 156.0).max(80.0), 30.0),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_2,
        );
        y += ov_card_h + 20.0;

        // 6-item Checkable Clean Region Matrix (2-column grid) + right-aligned presets
        self.painter.draw_text(
            ms.section_targets,
            Rect::new(px, y + 4.0, (pw - 280.0).max(120.0), 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        let preset_w = if is_en { 84.0 } else { 70.0 };
        let preset_x = px + pw - (preset_w * 3.0 + 12.0);
        self.draw_outline_btn(
            Rect::new(preset_x, y, preset_w, 24.0),
            ms.preset_gentle,
            gentle_on,
            false,
            UiAction::ApplyMemPreset(0),
        );
        self.draw_outline_btn(
            Rect::new(preset_x + preset_w + 6.0, y, preset_w, 24.0),
            ms.preset_deep,
            deep_on,
            false,
            UiAction::ApplyMemPreset(1),
        );
        self.draw_outline_btn(
            Rect::new(preset_x + (preset_w + 6.0) * 2.0, y, preset_w, 24.0),
            ms.preset_ws_only,
            ws_only,
            false,
            UiAction::ApplyMemPreset(2),
        );
        y += 30.0;

        let targets = [
            (
                0usize,
                ms.target_ws_title,
                ms.target_ws_desc,
                ms.badge_safe,
                false,
                self.mem_targets.working_sets,
            ),
            (
                1,
                ms.target_low_standby_title,
                ms.target_low_standby_desc,
                ms.badge_safe,
                false,
                self.mem_targets.low_priority_standby,
            ),
            (
                2,
                ms.target_full_standby_title,
                ms.target_full_standby_desc,
                ms.badge_aggressive,
                true,
                self.mem_targets.standby_list,
            ),
            (
                5,
                ms.target_combine_title,
                ms.target_combine_desc,
                ms.badge_safe,
                false,
                self.mem_targets.combine_pages,
            ),
            (
                3,
                ms.target_file_cache_title,
                ms.target_file_cache_desc,
                ms.badge_aggressive,
                true,
                self.mem_targets.system_file_cache,
            ),
            (
                4,
                ms.target_modified_title,
                ms.target_modified_desc,
                ms.badge_aggressive,
                true,
                self.mem_targets.modified_page_list,
            ),
        ];

        let cell_gap = 10.0;
        let cell_w = ((pw - cell_gap) * 0.5).max(160.0);
        let cell_h = 66.0;
        for (i, (idx, name, desc, tag, is_power, checked)) in targets.into_iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let cx = px + col as f32 * (cell_w + cell_gap);
            let cy = y + row as f32 * (cell_h + cell_gap);
            let cr = Rect::new(cx, cy, cell_w, cell_h);
            let hovered =
                !self.any_overlay_open() && cr.contains(self.hover_pos.0, self.hover_pos.1);
            widgets::draw_card_frame(
                &self.painter,
                cr,
                9.0,
                if hovered { t.hover } else { t.panel },
                if checked { t.accent } else { t.border },
            );

            let box_r = Rect::new(cr.x + 14.0, cr.y + 14.0, 16.0, 16.0);
            widgets::draw_checkbox(
                &self.painter,
                &t,
                box_r,
                checked,
                false,
                false,
                t.subtle,
                1.0,
            );

            let tag_r = Rect::new(cr.x + cr.w - 50.0, cr.y + 12.0, 36.0, 18.0);
            widgets::draw_pill_badge(
                &self.painter,
                tag_r,
                tag,
                if is_power {
                    fade_color(t.amber, 0.16)
                } else {
                    t.subtle
                },
                if is_power { t.amber } else { t.text_2 },
                None,
                FontStyle::Small,
            );

            self.painter.draw_text(
                name,
                Rect::new(cr.x + 38.0, cr.y + 12.0, (cr.w - 94.0).max(40.0), 20.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                desc,
                Rect::new(cr.x + 38.0, cr.y + 36.0, (cr.w - 52.0).max(40.0), 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );

            self.push_hit(cr, UiAction::ToggleMemTarget(idx));
        }
        y += 3.0 * (cell_h + cell_gap) + 12.0;

        // Auto-Clean Policy Card
        self.painter.draw_text(
            ms.section_auto,
            Rect::new(px, y, pw, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        y += 22.0;

        let policy_h = 116.0;
        let policy_card = Rect::new(px, y, pw, policy_h);
        widgets::draw_card_frame(&self.painter, policy_card, 10.0, t.panel, t.border);

        // Row 1: Threshold
        self.painter.draw_text(
            ms.auto_threshold_title,
            Rect::new(px + 16.0, y + 10.0, pw - 310.0, 18.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            ms.auto_threshold_desc,
            Rect::new(px + 16.0, y + 30.0, pw - 310.0, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        let thresh_opts: [(Option<u8>, &str); 5] = [
            (None, ms.opt_off),
            (Some(75), "75%"),
            (Some(80), "80%"),
            (Some(85), "85%"),
            (Some(90), "90%"),
        ];
        let tb_w = 48.0;
        let tb_gap = 6.0;
        let mut tbx = px + pw - 16.0 - (5.0 * tb_w + 4.0 * tb_gap);
        for (val, lbl) in thresh_opts {
            self.draw_outline_btn(
                Rect::new(tbx, y + 15.0, tb_w, 28.0),
                lbl,
                self.auto_clean_mem_threshold == val,
                false,
                UiAction::SetAutoCleanThreshold(val),
            );
            tbx += tb_w + tb_gap;
        }
        self.painter
            .draw_line(px, y + 58.5, px + pw, y + 58.5, 1.0, &t.border);

        // Row 2: Interval
        self.painter.draw_text(
            ms.auto_interval_title,
            Rect::new(px + 16.0, y + 68.0, pw - 290.0, 18.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            ms.auto_interval_desc,
            Rect::new(px + 16.0, y + 88.0, pw - 290.0, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        let int_opts: [(Option<u16>, &str); 4] = [
            (None, ms.opt_off),
            (Some(15), ms.opt_15m),
            (Some(30), ms.opt_30m),
            (Some(60), ms.opt_60m),
        ];
        let ib_w = 60.0;
        let mut ibx = px + pw - 16.0 - (4.0 * ib_w + 3.0 * tb_gap);
        for (val, lbl) in int_opts {
            self.draw_outline_btn(
                Rect::new(ibx, y + 73.0, ib_w, 28.0),
                lbl,
                self.auto_clean_interval_mins == val,
                false,
                UiAction::SetAutoCleanInterval(val),
            );
            ibx += ib_w + tb_gap;
        }
        y += policy_h + 22.0;

        // Clean Logs Card
        self.painter.draw_text(
            ms.section_recent,
            Rect::new(px, y, pw, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        y += 22.0;

        let log_rows = self.mem_clean_logs.len().max(1);
        let log_card_h = (log_rows as f32 * 40.0 + 8.0).max(56.0);
        let log_card = Rect::new(px, y, pw, log_card_h);
        widgets::draw_card_frame(&self.painter, log_card, 10.0, t.panel, t.border);

        if self.mem_clean_logs.is_empty() {
            widgets::draw_empty_state(&self.painter, &t, log_card, ms.empty_history, None, None);
        } else {
            for (idx, entry) in self.mem_clean_logs.iter().enumerate() {
                let ry = y + 4.0 + idx as f32 * 40.0;
                if idx > 0 {
                    self.painter.draw_line(
                        px + 16.0,
                        ry + 0.5,
                        px + pw - 16.0,
                        ry + 0.5,
                        1.0,
                        &t.border,
                    );
                }
                let time_str = format_unix_local_into(&mut text, entry.timestamp_unix);
                let short_time = time_str.split_whitespace().last().unwrap_or(time_str);
                self.painter.draw_text(
                    short_time,
                    Rect::new(px + 16.0, ry, 76.0, 40.0),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &t.text_3,
                );
                let trig_r = Rect::new(px + 96.0, ry + 10.0, 44.0, 20.0);
                widgets::draw_pill_badge(
                    &self.painter,
                    trig_r,
                    entry.trigger,
                    t.accent_soft,
                    t.text_1,
                    None,
                    FontStyle::Small,
                );
                format_text(
                    &mut text,
                    format_args!("{}% → {}% · ", entry.before_pct, entry.after_pct),
                );
                if entry.freed_bytes > 0 {
                    text.push_str(ms.freed_prefix);
                    write_freed_bytes(&mut text, entry.freed_bytes);
                } else {
                    text.push_str(ms.trimmed_label);
                }
                self.painter.draw_text(
                    &text,
                    Rect::new(px + 150.0, ry, pw - 166.0, 40.0),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &t.text_1,
                );
            }
        }
        self.fmt_buf = text;

        drop(_clip);
        self.clip_regions_since(hit_start, dbl_start, rclick_start, body);
    }

    pub(crate) fn draw_clean_progress_bar(&self, x: f32, y: f32, w: f32, h: f32, pct: f32) {
        let t = self.theme;
        let color = widgets::threshold_metric_color(&t, pct, t.accent);
        widgets::draw_progress_bar(
            &self.painter,
            &t,
            Rect::new(x, y, w, h),
            pct,
            color,
            3.0,
            0.0,
        );
    }
}
