//! Memory cleaner tab (`Memory.tsx` + `Headline.tsx` 1:1 native rewrite).

use std::fmt::Write;

use crate::components::widgets;
use crate::painter::{FontStyle, Rect, TextAlign};
use crate::theme::ThemeMode;
use crate::*;
use velt_core::{MemoryCleanTargets, format_unix_local_into};
use velt_state::AppState;

/// Estimate reclaimable bytes for each of the 6 clean targets from live memory overview.
fn estimate_target_bytes(ov: &velt_core::MemoryOverview) -> [u64; 6] {
    let active = ov.phys_used_bytes.saturating_sub(
        ov.kernel_paged_bytes
            .saturating_add(ov.kernel_nonpaged_bytes),
    );
    let standby = ov.system_cache_bytes;
    let modified = ov.kernel_paged_bytes / 3;
    [
        active / 8,  // 0: working_sets
        standby / 3, // 1: low_priority_standby
        standby,     // 2: standby_list (full)
        standby / 5, // 3: system_file_cache
        modified,    // 4: modified_page_list
        active / 24, // 5: combine_pages
    ]
}

fn estimate_selected_reclaim(targets: &MemoryCleanTargets, est: &[u64; 6]) -> u64 {
    let mut sum = 0u64;
    if targets.working_sets {
        sum = sum.saturating_add(est[0]);
    }
    if targets.low_priority_standby && !targets.standby_list {
        sum = sum.saturating_add(est[1]);
    }
    if targets.standby_list {
        sum = sum.saturating_add(est[2]);
    }
    if targets.system_file_cache {
        sum = sum.saturating_add(est[3]);
    }
    if targets.modified_page_list {
        sum = sum.saturating_add(est[4]);
    }
    if targets.combine_pages {
        sum = sum.saturating_add(est[5]);
    }
    sum
}

impl VeltUi {
    // Kernel pools and the system cache overlap physical memory counters.
    // The field partitions only the complementary used and available values.
    pub(crate) fn memory_used_cells(&self) -> usize {
        let ov = self.memory_overview;
        let used = ov.phys_used_bytes.min(ov.phys_total_bytes);
        (used as f64 * self.mem_cell_lit.len() as f64 / ov.phys_total_bytes.max(1) as f64).round()
            as usize
    }

    #[inline(never)]
    pub(crate) fn draw_memory_cleaner_tab(&mut self, r: Rect, _state: &AppState) {
        let t = self.theme;
        let is_dark = t.mode == ThemeMode::Dark;
        let mut text = std::mem::take(&mut self.fmt_buf);
        let ms = &velt_core::i18n::strings().ui_memory;
        let is_en = velt_core::i18n::is_en();
        let allow_hover = !self.any_overlay_open() && !self.col_menu_open;

        let ov = self.memory_overview;
        let est = estimate_target_bytes(&ov);
        let reclaim_bytes =
            estimate_selected_reclaim(&self.mem_targets, &est).min(ov.phys_used_bytes);

        // ── 1. Sky Headline (`Headline.tsx` `MemoryLine`) ──
        let body = self.draw_page_header(r, "", "", "");
        {
            let hx = r.x + 28.0;
            let hy = r.y + 12.0;
            let hh = 32.0;
            let mut cur_x = hx;

            if !is_en {
                let pre = "已用 ";
                let pw_txt = self.painter.measure_text_width(pre, FontStyle::Headline);
                self.painter.draw_text(
                    pre,
                    Rect::new(cur_x, hy, pw_txt + 4.0, hh),
                    FontStyle::Headline,
                    TextAlign::Left,
                    &t.text_2,
                );
                cur_x += pw_txt;
            }
            text.clear();
            write_mem_unit(&mut text, ov.phys_used_bytes, self.byte_unit);
            let n1_w = self.draw_rolling_text(
                6,
                &text,
                Rect::new(cur_x, hy, 140.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            cur_x += n1_w;

            let mid = if is_en {
                " in use · Est. savings: "
            } else {
                "，预计可释放 "
            };
            let mid_w = self.painter.measure_text_width(mid, FontStyle::Headline);
            self.painter.draw_text(
                mid,
                Rect::new(cur_x, hy, mid_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_2,
            );
            cur_x += mid_w;

            text.clear();
            write_mem_unit(&mut text, reclaim_bytes, self.byte_unit);
            let n2_w = self.draw_rolling_text(
                7,
                &text,
                Rect::new(cur_x, hy, (r.w - cur_x - 22.0).max(120.0), hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            cur_x += n2_w;

            if let Some(hotkey) = self.memory_clean_hotkey {
                text.clear();
                let _ = write!(text, "{}{hotkey}", ms.hotkey_prefix);
                let hw = self.painter.measure_text_width(&text, FontStyle::SmallMono) + 16.0;
                let hotkey_x = (r.x + r.w - 28.0 - hw).round();
                let hotkey_y = if hotkey_x > cur_x + 12.0 {
                    r.y + 16.0
                } else {
                    r.y + 47.0
                };
                let hr = Rect::new(hotkey_x, hotkey_y, hw, 24.0);
                let hbg = fade_color(t.ink, if is_dark { 0.08 } else { 0.05 });
                self.painter.fill_rounded_rect(hr, 6.0, &hbg);
                self.painter.draw_text(
                    &text,
                    hr,
                    FontStyle::SmallMono,
                    TextAlign::Center,
                    &t.text_2,
                );
            }
        }

        self.list_scroll.viewport = body;

        let pw = (body.w - 56.0)
            .clamp(560.0, 1280.0)
            .min(body.w - 32.0)
            .max(280.0);
        let px = (body.x + (body.w - pw) * 0.5).floor();
        let two_col = pw >= if is_en { 1000.0 } else { 900.0 };
        let col_gap = 48.0_f32;
        let left_w = if two_col {
            ((pw - col_gap) * 0.57).floor()
        } else {
            pw
        };
        let right_w = if two_col {
            (pw - col_gap - left_w).max(260.0)
        } else {
            pw
        };

        // Memory Field natural height (32 x 14 square cells)
        let cols: usize = 32;
        let rows: usize = 14;
        let gap = 3.0_f32;
        let cell_sz = ((left_w - gap * (cols - 1) as f32) / cols as f32).clamp(6.0, 22.0);
        let grid_w = cell_sz * cols as f32 + gap * (cols - 1) as f32;
        let cell_h = if two_col {
            cell_sz
        } else {
            cell_sz.min((body.h * 0.024).clamp(6.0, 12.0))
        };
        let grid_h = cell_h * rows as f32 + gap * (rows - 1) as f32;

        let left_section_h = grid_h + 22.0 + 52.0;
        let row_h = 46.0_f32;
        let row_gap = 4.0_f32;
        let right_section_h = 34.0 + 6.0 * (row_h + row_gap) + 14.0 + 46.0;
        let top_block_h = if two_col {
            left_section_h.max(right_section_h)
        } else {
            left_section_h + 28.0 + right_section_h
        };

        let auto_h: f32 = 26.0 + 56.0 + 56.0;
        let log_rows = self.mem_clean_logs.len().clamp(1, 6);
        let log_h = 26.0 + (log_rows as f32 * 44.0).max(52.0);
        let bottom_block_h = if two_col {
            auto_h.max(log_h)
        } else {
            auto_h + 28.0 + log_h
        };

        let strip_alloc = if cfg!(feature = "plus") {
            #[cfg(feature = "plus")]
            {
                crate::plus::pages::memory_list_strip_height(self, pw) + 10.0
            }
            #[cfg(not(feature = "plus"))]
            {
                0.0
            }
        } else {
            0.0
        };
        let total_content_h = 18.0 + strip_alloc + top_block_h + 40.0 + bottom_block_h + 28.0;
        self.list_scroll.content_h = total_content_h.max(body.h);
        self.clamp_list_scroll(body.h, self.list_scroll.content_h);

        #[allow(unused_mut)]
        let mut top_y = (body.y + 18.0 - self.list_scroll.offset).round();
        #[cfg(feature = "plus")]
        {
            top_y = crate::plus::pages::draw_memory_list_strip(self, px, top_y, pw);
        }

        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(body);

        let rx = if two_col { px + left_w + col_gap } else { px };
        let right_top_y = if two_col {
            top_y
        } else {
            top_y + left_section_h + 28.0
        };

        // Pre-detect which clean target row is hovered so the Memory Field can highlight its cells (`Memory.tsx`)
        let target_order: [usize; 6] = [0, 1, 5, 2, 3, 4];
        let mut hovered_target: Option<usize> = None;
        if allow_hover {
            let list_y0 = right_top_y + 34.0;
            for (slot_i, &tid) in target_order.iter().enumerate() {
                let cr = Rect::new(
                    rx - 8.0,
                    list_y0 + slot_i as f32 * (row_h + row_gap),
                    right_w + 16.0,
                    row_h,
                );
                if cr.contains(self.hover_pos.0, self.hover_pos.1) {
                    hovered_target = Some(tid);
                    break;
                }
            }
        }

        // ── 2. LEFT COLUMN: 448-Cell (32×14) Live Memory Field + Borderless Legend ──
        let total_cells = (cols * rows) as f32;
        let total_bytes = ov.phys_total_bytes.max(1) as f64;
        let kernel_bytes = ov
            .kernel_paged_bytes
            .saturating_add(ov.kernel_nonpaged_bytes);
        let avail_bytes = if ov.phys_avail_bytes > 0 {
            ov.phys_avail_bytes
        } else {
            ov.phys_total_bytes.saturating_sub(ov.phys_used_bytes)
        };
        let commit_pct = if ov.commit_limit_bytes > 0 {
            (ov.commit_total_bytes as f32 / ov.commit_limit_bytes as f32) * 100.0
        } else {
            0.0
        };

        let used = self.memory_used_cells();
        let previous = self.mem_prev_used.unwrap_or(used);
        let hover_cells = hovered_target.map_or(0, |index| {
            let bytes = est[index].min(ov.phys_used_bytes);
            ((bytes as f64 / total_bytes * total_cells as f64).round() as usize).min(used)
        });

        let gx0 = px + (left_w - grid_w) * 0.5;
        let gy0 = top_y;
        let rad = (cell_h * 0.22).clamp(1.6, 4.0);

        let c_active = fade_color(t.ink, 0.80);
        let c_free = fade_color(t.ink, if is_dark { 0.08 } else { 0.055 });
        // Cobalt Blue `--peak` ONLY on the sweep scanline (`Memory.tsx` `bg-peak`)
        let c_sweep = t.accent;
        let phase = self.mem_clean_phase;
        let sweeping = phase == 1;
        let elapsed = self.mem_clean_elapsed;
        let scan_t = (elapsed / 1.12).clamp(0.0, 1.0);
        let scan_alpha = if !sweeping || elapsed >= 1.16 {
            0.0
        } else if scan_t < 0.06 {
            scan_t / 0.06
        } else if scan_t > 0.92 {
            ((1.0 - scan_t) / 0.08).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let sweep_col = scan_t * (cols as f32);
        let active_hover = if phase == 0 && hover_cells > 0 {
            hovered_target
        } else {
            None
        };
        self.mem_hover_target = active_hover;
        let color_for_cut = |index, cut| if index < cut { c_active } else { c_free };
        let dim_t = self.mem_hover_dim;
        for col_i in 0..cols {
            let cx = gx0 + col_i as f32 * (cell_sz + gap);
            // Column-staggered 420ms wave transition (`Memory.tsx`: delay = col * 30ms)
            let col_u = if sweeping {
                ((elapsed - col_i as f32 * 0.030) / 0.42).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let col_eased = 1.0 - (1.0 - col_u).powf(2.4);

            for row_i in 0..rows {
                let cy = gy0 + row_i as f32 * (cell_h + gap);
                let col_idx = col_i * rows + row_i;
                let base_col = color_for_cut(col_idx, used);
                let is_lit_now =
                    active_hover.is_some() && col_idx < used && col_idx >= used - hover_cells;
                self.mem_cell_lit_target[col_idx] = u8::from(is_lit_now);

                let mut shrink = 0.0_f32;
                let final_col = if sweeping {
                    let prev_col = color_for_cut(col_idx, previous);
                    let mut col = lerp_color(prev_col, base_col, col_eased);
                    // Subtle elastic release pulse on cells as the wave sweeps across them
                    let dist = (col_i as f32 - sweep_col).abs();
                    if dist < 2.6 && scan_alpha > 0.01 {
                        let glow = (1.0 - dist / 2.6).powi(2) * 0.55 * scan_alpha;
                        col = lerp_color(col, c_sweep, glow);
                        shrink = cell_sz * 0.05 * (1.0 - dist / 2.6) * scan_alpha;
                    }
                    col
                } else {
                    let lit_t = self.mem_cell_lit[col_idx];
                    if dim_t > 0.001 || lit_t > 0.001 {
                        shrink = cell_sz * 0.07 * lit_t;
                        let non_lit_alpha = (1.0 - dim_t * (1.0 - lit_t) * 0.85).clamp(0.15, 1.0);
                        let dimmed = fade_color(base_col, non_lit_alpha);
                        lerp_color(dimmed, t.ink, lit_t)
                    } else {
                        base_col
                    }
                };
                let cell_r = if shrink > 0.05 {
                    Rect::new(
                        cx + shrink,
                        cy + shrink,
                        (cell_sz - shrink * 2.0).max(2.0),
                        (cell_h - shrink * 2.0).max(2.0),
                    )
                } else {
                    Rect::new(cx, cy, cell_sz, cell_h)
                };
                self.painter.fill_rounded_rect(cell_r, rad, &final_col);
            }
        }
        if scan_alpha > 0.005 {
            let line_x = (gx0 + scan_t * grid_w).round();
            let halo = fade_color(c_sweep, 0.16 * scan_alpha);
            self.painter.fill_rounded_rect(
                Rect::new(line_x - 5.0, gy0 - 6.0, 10.0, grid_h + 12.0),
                5.0,
                &halo,
            );
            self.painter.fill_rounded_rect(
                Rect::new(line_x - 1.0, gy0 - 8.0, 2.0, grid_h + 16.0),
                1.0,
                &fade_color(c_sweep, scan_alpha),
            );
        }

        // Borderless editorial legend row beneath the Memory Field
        let leg_y = gy0 + grid_h + 20.0;
        let leg_items = [
            (
                if is_en { "In use" } else { "使用中" },
                ov.phys_used_bytes,
                Some(c_active),
            ),
            (
                if is_en { "Available" } else { "可用" },
                avail_bytes,
                Some(c_free),
            ),
            (
                if is_en { "Kernel pools" } else { "内核池" },
                kernel_bytes,
                None,
            ),
            (
                if is_en {
                    "System cache"
                } else {
                    "系统缓存"
                },
                ov.system_cache_bytes,
                None,
            ),
            (
                if is_en { "Committed" } else { "提交内存" },
                ov.commit_total_bytes,
                None,
            ),
        ];
        let leg_col_w = (left_w / 5.35).floor();
        for (idx, (lbl, bytes, swatch)) in leg_items.into_iter().enumerate() {
            let lx = px + idx as f32 * leg_col_w + if idx >= 2 { 8.0 } else { 0.0 };
            let w = if idx == 4 {
                px + left_w - lx
            } else {
                leg_col_w - 5.0
            };
            let mut label_x = lx;
            if let Some(color) = swatch {
                let sw_r = Rect::new(lx, leg_y + 3.0, 10.0, 10.0);
                self.painter.fill_rounded_rect(sw_r, 2.5, &color);
                if idx == 1 {
                    self.painter
                        .stroke_rounded_rect(sw_r, 2.5, 1.0, &fade_color(t.ink, 0.16));
                }
                label_x += 15.0;
            } else if idx == 2 {
                self.painter.draw_line(
                    lx - 8.5,
                    leg_y + 2.0,
                    lx - 8.5,
                    leg_y + 42.0,
                    1.0,
                    &t.border,
                );
            }
            self.painter.draw_text(
                lbl,
                Rect::new(label_x, leg_y, w - (label_x - lx), 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            text.clear();
            write_mem_unit(&mut text, bytes, self.byte_unit);
            if idx == 4 && ov.commit_limit_bytes > 0 {
                let _ = write!(text, " ({:.0}%)", Fixed::new(commit_pct));
            }
            let style = if self.painter.measure_text_width(&text, FontStyle::SubFigure) + 2.0 <= w {
                FontStyle::SubFigure
            } else {
                FontStyle::BodyMedium
            };
            self.painter.draw_text(
                &text,
                Rect::new(lx, leg_y + 18.0, w, 24.0),
                style,
                TextAlign::Left,
                &t.text_1,
            );
        }

        // ── 3. RIGHT COLUMN: What to Clean + Presets + Borderless Checklist + Full-Width Ink Button ──
        let mut ry = right_top_y;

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

        let preset_w = if is_en { 72.0 } else { 60.0 };
        let preset_total_w = preset_w * 3.0 + 8.0;
        self.painter.draw_text(
            ms.section_targets,
            Rect::new(
                rx,
                ry + 2.0,
                (right_w - preset_total_w - 8.0).max(80.0),
                22.0,
            ),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        let preset_x = rx + right_w - preset_total_w;
        for (p_idx, (lbl, on)) in [
            (ms.preset_gentle, gentle_on),
            (ms.preset_deep, deep_on),
            (ms.preset_ws_only, ws_only),
        ]
        .into_iter()
        .enumerate()
        {
            let pr = Rect::new(
                preset_x + p_idx as f32 * (preset_w + 4.0),
                ry,
                preset_w,
                24.0,
            );
            widgets::draw_filter_pill(
                &self.painter,
                &t,
                self.hover_pos,
                allow_hover,
                &mut self.hit_regions,
                pr,
                lbl,
                on,
                widgets::FilterPillStyle::InkCapsule,
                FontStyle::Small,
                UiAction::ApplyMemPreset(p_idx as u8),
            );
        }
        ry += 34.0;

        let targets = [
            (
                0usize,
                ms.target_ws_title,
                ms.target_ws_desc,
                false,
                self.mem_targets.working_sets,
            ),
            (
                1,
                ms.target_low_standby_title,
                ms.target_low_standby_desc,
                false,
                self.mem_targets.low_priority_standby,
            ),
            (
                5,
                ms.target_combine_title,
                ms.target_combine_desc,
                false,
                self.mem_targets.combine_pages,
            ),
            (
                2,
                ms.target_full_standby_title,
                ms.target_full_standby_desc,
                true,
                self.mem_targets.standby_list,
            ),
            (
                3,
                ms.target_file_cache_title,
                ms.target_file_cache_desc,
                true,
                self.mem_targets.system_file_cache,
            ),
            (
                4,
                ms.target_modified_title,
                ms.target_modified_desc,
                true,
                self.mem_targets.modified_page_list,
            ),
        ];

        let strong_lbl = if is_en { "Strong" } else { "强力" };
        for (idx, name, desc, is_power, checked) in targets {
            let cr = Rect::new(rx - 8.0, ry, right_w + 16.0, row_h);
            let hovered = allow_hover && cr.contains(self.hover_pos.0, self.hover_pos.1);
            if hovered {
                self.painter.fill_rounded_rect(cr, 8.0, &t.hover);
            }

            let box_r = Rect::new(rx + 2.0, ry + 15.0, 16.0, 16.0);
            widgets::draw_checkbox(
                &self.painter,
                &t,
                box_r,
                checked,
                hovered,
                true,
                t.subtle,
                1.0,
            );

            // Right-aligned estimated reclaimable bytes (`Memory.tsx`)
            let covered = idx == 1 && self.mem_targets.standby_list;
            text.clear();
            write_mem_unit(&mut text, est[idx], self.byte_unit);
            if covered {
                text.clear();
                text.push_str(if is_en { "Included" } else { "已包含" });
            }
            let est_w =
                (self.painter.measure_text_width(&text, FontStyle::SmallMono) + 2.0).max(68.0);
            self.painter.draw_text(
                &text,
                Rect::new(rx + right_w - est_w, ry, est_w, row_h),
                FontStyle::SmallMono,
                TextAlign::Right,
                if checked && !covered {
                    &t.text_1
                } else {
                    &t.text_3
                },
            );

            // Title + inline amber "Strong" tag for strong targets
            let title_x = rx + 28.0;
            let title_max_w = (right_w - 28.0 - est_w - 8.0).max(60.0);
            self.painter.draw_text(
                name,
                Rect::new(title_x, ry + 6.0, title_max_w, 18.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            if is_power {
                let name_w = self.painter.measure_text_width(name, FontStyle::BodyMedium);
                let tag_x = title_x + name_w + 8.0;
                if tag_x + 32.0 < rx + right_w - est_w {
                    self.painter.draw_text(
                        strong_lbl,
                        Rect::new(tag_x, ry + 7.0, 44.0, 16.0),
                        FontStyle::Small,
                        TextAlign::Left,
                        &t.amber,
                    );
                }
            }
            self.painter.draw_text(
                desc,
                Rect::new(title_x, ry + 25.0, title_max_w, 15.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            self.push_hit(cr, UiAction::ToggleMemTarget(idx));
            ry += row_h + row_gap;
        }

        // Full-width Solid Ink Clean Button (`Memory.tsx` `h-12 w-full rounded-xl bg-ink`)
        ry += 12.0;
        let btn_r = Rect::new(rx, ry, right_w, 46.0);
        let any_target = self.mem_targets.working_sets
            || self.mem_targets.low_priority_standby
            || self.mem_targets.standby_list
            || self.mem_targets.system_file_cache
            || self.mem_targets.modified_page_list
            || self.mem_targets.combine_pages;
        let can_click = any_target && phase == 0;
        let bhov = allow_hover && can_click && btn_r.contains(self.hover_pos.0, self.hover_pos.1);
        let btn_bg = if !any_target {
            fade_color(t.ink, 0.35)
        } else if bhov {
            fade_color(t.ink, 0.88)
        } else {
            t.ink
        };
        self.painter.fill_rounded_rect(btn_r, 12.0, &btn_bg);
        {
            let _btn_clip = self.painter.push_clip(btn_r);
            if phase == 1 {
                let prog = (elapsed / 1.30).clamp(0.0, 1.0);
                let sheen_w = (btn_r.w * prog).clamp(0.0, btn_r.w);
                self.painter.fill_rounded_rect(
                    Rect::new(btn_r.x, btn_r.y, sheen_w, btn_r.h),
                    12.0,
                    &fade_color(t.ink_inv, 0.18),
                );
            }
            let lbl_anim = self.mem_btn_label_anim.clamp(0.0, 1.0);
            let lbl_dy = (1.0 - lbl_anim) * 10.0;
            let lbl_col = fade_color(t.ink_inv, lbl_anim);
            let lbl_r = Rect::new(btn_r.x, btn_r.y + lbl_dy, btn_r.w, btn_r.h);

            text.clear();
            if phase == 1 {
                text.push_str(if is_en { "Cleaning" } else { "正在清理" });
                self.painter.draw_text(
                    &text,
                    lbl_r,
                    FontStyle::BodyMedium,
                    TextAlign::Center,
                    &lbl_col,
                );
            } else if phase == 2 {
                if self.mem_clean_done_freed > 0 {
                    text.push_str(if is_en { "Freed " } else { "已释放 " });
                    write_mem_unit(&mut text, self.mem_clean_done_freed, self.byte_unit);
                } else {
                    text.push_str(ms.trimmed_label);
                }
                let tw = self
                    .painter
                    .measure_text_width(&text, FontStyle::BodyMedium);
                let total_w = 18.0 + tw;
                let sx = btn_r.x + (btn_r.w - total_w) * 0.5;
                self.draw_checkmark(sx + 6.0, lbl_r.y + lbl_r.h * 0.5, &lbl_col);
                self.painter.draw_text(
                    &text,
                    Rect::new(sx + 18.0, lbl_r.y, tw + 6.0, lbl_r.h),
                    FontStyle::BodyMedium,
                    TextAlign::Left,
                    &lbl_col,
                );
            } else if !any_target {
                text.push_str(if is_en {
                    "Pick something to clean"
                } else {
                    "先选择要清理的内容"
                });
                self.painter.draw_text(
                    &text,
                    lbl_r,
                    FontStyle::BodyMedium,
                    TextAlign::Center,
                    &lbl_col,
                );
            } else {
                text.push_str(if is_en {
                    "Free up about "
                } else {
                    "清理，腾出约 "
                });
                write_mem_unit(&mut text, reclaim_bytes, self.byte_unit);
                self.painter.draw_text(
                    &text,
                    lbl_r,
                    FontStyle::BodyMedium,
                    TextAlign::Center,
                    &lbl_col,
                );
            }
        }
        if can_click {
            self.push_hit(btn_r, UiAction::CleanMemoryCustom);
        }

        // ── 4. BOTTOM TWO-COLUMN SECTION: Auto-Clean (left) & Recent History (right) ──
        let bottom_top = top_y + top_block_h + 40.0;
        let mut ay = bottom_top;

        self.painter.draw_text(
            ms.section_auto,
            Rect::new(px, ay, left_w, 18.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        ay += 24.0;
        self.painter
            .draw_line(px, ay + 0.5, px + left_w, ay + 0.5, 1.0, &t.border);

        // Auto Row 1: Threshold
        let thresh_opts: [(Option<u8>, &str); 5] = [
            (None, ms.opt_off),
            (Some(75), "75%"),
            (Some(80), "80%"),
            (Some(85), "85%"),
            (Some(90), "90%"),
        ];
        let tb_w = 46.0;
        let tb_gap = 4.0;
        let tb_total = 5.0 * tb_w + 4.0 * tb_gap;
        self.painter.draw_text(
            ms.auto_threshold_title,
            Rect::new(px, ay + 9.0, (left_w - tb_total - 12.0).max(80.0), 18.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            ms.auto_threshold_desc,
            Rect::new(px, ay + 29.0, (left_w - tb_total - 12.0).max(80.0), 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        let mut tbx = px + left_w - tb_total;
        for (val, lbl) in thresh_opts {
            widgets::draw_filter_pill(
                &self.painter,
                &t,
                self.hover_pos,
                allow_hover,
                &mut self.hit_regions,
                Rect::new(tbx, ay + 14.0, tb_w, 26.0),
                lbl,
                self.auto_clean_mem_threshold == val,
                widgets::FilterPillStyle::InkCapsule,
                FontStyle::Small,
                UiAction::SetAutoCleanThreshold(val),
            );
            tbx += tb_w + tb_gap;
        }
        ay += 56.0;
        self.painter
            .draw_line(px, ay + 0.5, px + left_w, ay + 0.5, 1.0, &t.border);

        // Auto Row 2: Interval
        let int_opts: [(Option<u16>, &str); 4] = [
            (None, ms.opt_off),
            (Some(15), ms.opt_15m),
            (Some(30), ms.opt_30m),
            (Some(60), ms.opt_60m),
        ];
        let ib_w = 56.0;
        let ib_total = 4.0 * ib_w + 3.0 * tb_gap;
        self.painter.draw_text(
            ms.auto_interval_title,
            Rect::new(px, ay + 9.0, (left_w - ib_total - 12.0).max(80.0), 18.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            ms.auto_interval_desc,
            Rect::new(px, ay + 29.0, (left_w - ib_total - 12.0).max(80.0), 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        let mut ibx = px + left_w - ib_total;
        for (val, lbl) in int_opts {
            widgets::draw_filter_pill(
                &self.painter,
                &t,
                self.hover_pos,
                allow_hover,
                &mut self.hit_regions,
                Rect::new(ibx, ay + 14.0, ib_w, 26.0),
                lbl,
                self.auto_clean_interval_mins == val,
                widgets::FilterPillStyle::InkCapsule,
                FontStyle::Small,
                UiAction::SetAutoCleanInterval(val),
            );
            ibx += ib_w + tb_gap;
        }
        ay += 56.0;
        self.painter
            .draw_line(px, ay + 0.5, px + left_w, ay + 0.5, 1.0, &t.border);

        // Recent Clean Logs (`Memory.tsx` right bottom column)
        let log_x = if two_col { rx } else { px };
        let log_w = if two_col { right_w } else { pw };
        let mut ly = if two_col { bottom_top } else { ay + 28.0 };

        self.painter.draw_text(
            ms.section_recent,
            Rect::new(log_x, ly, log_w, 18.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        if self.mem_session_freed_bytes > 0 {
            text.clear();
            text.push_str(if is_en { "Session: " } else { "本次累计 " });
            write_mem_unit(&mut text, self.mem_session_freed_bytes, self.byte_unit);
            self.painter.draw_text(
                &text,
                Rect::new(log_x, ly, log_w, 18.0),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_3,
            );
        }
        ly += 24.0;
        self.painter
            .draw_line(log_x, ly + 0.5, log_x + log_w, ly + 0.5, 1.0, &t.border);

        if self.mem_clean_logs.is_empty() {
            self.painter.draw_text(
                if is_en {
                    "Your first cleanup will appear here."
                } else {
                    "首次清理后，记录会显示在这里。"
                },
                Rect::new(log_x, ly + 16.0, log_w, 24.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        } else {
            for (row_idx, entry) in self.mem_clean_logs.iter().take(6).enumerate() {
                let enter_t = if row_idx == 0 {
                    self.mem_log_enter_anim.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let cur_row_h = (44.0 * enter_t).max(0.0);
                let row_y = ly;
                let c_primary = fade_color(t.text_1, enter_t);
                let c_muted = fade_color(t.text_3, enter_t);
                let c_div = fade_color(t.border, enter_t);

                let _row_clip = (enter_t < 0.998).then(|| {
                    self.painter
                        .push_clip(Rect::new(log_x, row_y, log_w, cur_row_h))
                });
                let time_str = format_unix_local_into(&mut text, entry.timestamp_unix);
                let short_time = time_str.split_whitespace().last().unwrap_or(time_str);
                let time_w = self
                    .painter
                    .measure_text_width(short_time, FontStyle::SmallMono);
                self.painter.draw_text(
                    short_time,
                    Rect::new(log_x, row_y, time_w + 4.0, cur_row_h),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &c_primary,
                );
                self.painter.draw_text(
                    entry.trigger,
                    Rect::new(log_x + time_w + 10.0, row_y, 72.0, cur_row_h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &c_muted,
                );

                let freed_w = 76.0;
                let pct_x = log_x + log_w - freed_w - 88.0;
                format_text(
                    &mut text,
                    format_args!("{}% → {}%", entry.before_pct, entry.after_pct),
                );
                self.painter.draw_text(
                    &text,
                    Rect::new(pct_x, row_y, 82.0, cur_row_h),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &c_muted,
                );

                text.clear();
                if entry.freed_bytes > 0 {
                    write_mem_unit(&mut text, entry.freed_bytes, self.byte_unit);
                } else {
                    text.push_str(ms.trimmed_label);
                }
                self.painter.draw_text(
                    &text,
                    Rect::new(log_x + log_w - freed_w, row_y, freed_w, cur_row_h),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &c_primary,
                );

                drop(_row_clip);
                ly += cur_row_h;
                self.painter
                    .draw_line(log_x, ly + 0.5, log_x + log_w, ly + 0.5, 1.0, &c_div);
            }
        }
        self.fmt_buf = text;

        drop(_clip);
        self.clip_regions_since(hit_start, dbl_start, rclick_start, body);
        self.draw_scrollbar();
    }
}
