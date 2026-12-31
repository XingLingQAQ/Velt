//! Memory cleaner tab (`Memory.tsx` + `Headline.tsx` 1:1 native rewrite).

use std::fmt::Write;

use crate::memory_motion::{self, COLS, Phase, ROWS};
use crate::painter::{FontStyle, Rect, TextAlign};
use crate::theme::ThemeMode;
use crate::*;
use velt_core::format_unix_local_into;
use velt_state::AppState;

impl VeltUi {
    // Kernel pools and the system cache overlap physical memory counters.
    // The field partitions only the complementary used and available values.
    pub(crate) fn memory_used_cells(&self) -> usize {
        let ov = self.memory_overview;
        memory_motion::used_cells(ov.phys_used_bytes, ov.phys_total_bytes)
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
        let measured = ov.phys_total_bytes > 0;
        // ── 1. Sky Headline (`Headline.tsx` `MemoryLine`) ──
        let pad_x = super::paper_gutter(r.w);
        let body = self.draw_page_header(r, "", "", "");
        {
            let hx = r.x + pad_x;
            let hy = r.y + 12.0;
            let hh = 32.0;
            let mut cur_x = hx;

            if !measured {
                let wait = velt_core::i18n::choose("等待内存数据…", "Waiting for memory data…");
                self.painter.draw_text(
                    wait,
                    Rect::new(hx, hy, r.w - 2. * pad_x, hh),
                    FontStyle::Headline,
                    TextAlign::Left,
                    &t.text_1,
                );
                cur_x += self.painter.measure_text_width(wait, FontStyle::Headline);
            } else {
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
                    " in use · Available: "
                } else {
                    "，可用 "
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
                write_mem_unit(
                    &mut text,
                    ov.phys_total_bytes.saturating_sub(ov.phys_used_bytes),
                    self.byte_unit,
                );
                let n2_w = self.draw_rolling_text(
                    7,
                    &text,
                    Rect::new(cur_x, hy, (r.w - cur_x - 22.0).max(120.0), hh),
                    FontStyle::Headline,
                    TextAlign::Left,
                    &t.text_1,
                );
                cur_x += n2_w;
            }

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

        let pw = (body.w - 2.0 * pad_x)
            .clamp(560.0, 1280.0)
            .min(body.w - 32.0)
            .max(280.0);
        let px = (body.x + (body.w - pw) * 0.5).floor();
        // Keep the field alongside the command even at 720 DIP. On short windows
        // the field travels with the viewport until the controls have scrolled out.
        let two_col = pw >= 650.;
        let compact = pw < if is_en { 1000. } else { 900. };
        let split_bottom = two_col && !compact;
        let col_gap = if compact { 28. } else { 48. };
        let left_w = if two_col {
            ((pw - col_gap) * if compact { 0.48 } else { 0.57 }).floor()
        } else {
            pw
        };
        let right_w = if two_col {
            (pw - col_gap - left_w).max(260.0)
        } else {
            pw
        };

        // Memory Field natural height (32 x 14 square cells)
        let cols = COLS;
        let rows = ROWS;
        let gap = if compact { 2. } else { 3. };
        let cell_sz = ((left_w - gap * (cols - 1) as f32) / cols as f32).clamp(6.0, 22.0);
        let grid_w = cell_sz * cols as f32 + gap * (cols - 1) as f32;
        let cell_h = cell_sz;
        let grid_h = cell_h * rows as f32 + gap * (rows - 1) as f32;

        let wrap_legend = left_w < 530.;
        let legend_extra = if wrap_legend { 54. } else { 0. };
        let left_section_h = grid_h + 90. + legend_extra;
        let row_h = 46.0_f32;
        let row_gap = 4.0_f32;
        let right_base_h = 34.0 + 6.0 * (row_h + row_gap) + 14.0 + 46.0;
        #[cfg(feature = "plus")]
        let advanced_h = 12.0 + crate::plus::pages::memory_list_strip_height(self);
        #[cfg(not(feature = "plus"))]
        let advanced_h = 0.0;
        let right_section_h = right_base_h + advanced_h;
        let top_block_h = if two_col {
            left_section_h.max(right_section_h)
        } else {
            left_section_h + 28.0 + right_section_h
        };

        let auto_h: f32 = 26.0 + 56.0 + 56.0;
        let log_rows = self.mem_clean_logs.len().clamp(1, 6);
        let log_h = 26.0 + (log_rows as f32 * 44.0).max(52.0);
        let bottom_block_h = if split_bottom {
            auto_h.max(log_h)
        } else {
            auto_h + 28.0 + log_h
        };

        let total_content_h = 18.0 + top_block_h + 40.0 + bottom_block_h + 28.0;
        self.list_scroll.content_h = total_content_h.max(body.h);
        self.clamp_list_scroll(body.h, self.list_scroll.content_h);

        let top_y = (body.y + 18.0 - self.list_scroll.offset).round();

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

        // Only the two complementary physical memory counters map to grid cells.
        let kernel_bytes = ov
            .kernel_paged_bytes
            .saturating_add(ov.kernel_nonpaged_bytes);
        let avail_bytes = ov.phys_total_bytes.saturating_sub(ov.phys_used_bytes);
        let commit_pct = if ov.commit_limit_bytes > 0 {
            (ov.commit_total_bytes as f32 / ov.commit_limit_bytes as f32) * 100.0
        } else {
            0.0
        };

        let used = self.memory_used_cells();
        let now = self.frame_time();
        if measured {
            self.cleaning.observe(now, used, self.motion_enabled);
        }
        let phase = self.cleaning.phase;
        let gx0 = px + (left_w - grid_w) * 0.5;
        let gy0 = if two_col {
            top_y
                + self
                    .list_scroll
                    .offset
                    .clamp(0., (right_base_h - left_section_h).max(0.))
        } else {
            top_y
        };
        let rad = (cell_h * 0.22).clamp(1.6, 4.0);
        let c_active = fade_color(t.ink, 0.80);
        let c_free = fade_color(t.ink, if is_dark { 0.08 } else { 0.055 });
        let leg_y = gy0 + grid_h + 20.0;
        let legend_rect = |idx: usize| {
            if wrap_legend {
                let (row, col, width) = match idx {
                    0 | 1 => (0, idx, left_w * 0.5),
                    4 => (1, 2, left_w * 0.3),
                    _ => (1, idx - 2, left_w * 0.3),
                };
                let x = px + col as f32 * width;
                Rect::new(
                    x,
                    leg_y + row as f32 * 54.,
                    if idx == 4 {
                        px + left_w - x
                    } else {
                        width - 5.
                    },
                    42.,
                )
            } else {
                let w = (left_w / 5.35).floor();
                let x = px + idx as f32 * w + if idx >= 2 { 8. } else { 0. };
                Rect::new(
                    x,
                    leg_y,
                    if idx == 4 { px + left_w - x } else { w - 5. },
                    42.,
                )
            }
        };
        let allow_hover = allow_hover && body.contains(self.hover_pos.0, self.hover_pos.1);
        let targets = [
            (
                0usize,
                if is_en {
                    "Working sets"
                } else {
                    "进程工作集"
                },
                if is_en {
                    "Trim idle pages from running apps"
                } else {
                    "收回进程暂时不用的内存页"
                },
                false,
                self.mem_targets.working_sets,
            ),
            (
                1,
                if is_en {
                    "Low-priority standby"
                } else {
                    "低优先级备用列表"
                },
                if is_en {
                    "Drop rarely used cached pages"
                } else {
                    "释放很少用到的缓存页"
                },
                false,
                self.mem_targets.low_priority_standby,
            ),
            (
                5,
                if is_en {
                    "Combine pages"
                } else {
                    "合并重复页"
                },
                if is_en {
                    "Keep one copy of identical pages"
                } else {
                    "相同的只读页只保留一份"
                },
                false,
                self.mem_targets.combine_pages,
            ),
            (
                2,
                if is_en {
                    "Entire standby list"
                } else {
                    "全部备用列表"
                },
                if is_en {
                    "Clear standby cache; apps may reopen slower"
                } else {
                    "清空备用缓存，重新打开应用可能变慢"
                },
                true,
                self.mem_targets.standby_list,
            ),
            (
                3,
                if is_en {
                    "System file cache"
                } else {
                    "系统文件缓存"
                },
                if is_en {
                    "Trim the system file cache"
                } else {
                    "收缩系统文件缓存的工作集"
                },
                true,
                self.mem_targets.system_file_cache,
            ),
            (
                4,
                if is_en {
                    "Modified pages"
                } else {
                    "已修改的页"
                },
                if is_en {
                    "Write modified pages to disk"
                } else {
                    "将已修改的内存页写入磁盘"
                },
                true,
                self.mem_targets.modified_page_list,
            ),
        ];

        let row_rect = |i: usize| {
            Rect::new(
                rx - 8.,
                right_top_y + 34. + i as f32 * (row_h + row_gap),
                right_w + 16.,
                row_h,
            )
        };
        let contains = |r: Rect| r.contains(self.hover_pos.0, self.hover_pos.1);
        let target_row = (0..targets.len()).find(|&i| allow_hover && contains(row_rect(i)));
        // Highlight the related counter, never a speculative number of reclaimable pages.
        // Standby belongs to available memory. System cache is an overlapping counter.
        let group = if !measured || phase != Phase::Idle || !allow_hover {
            None
        } else if let Some(row) = target_row {
            Some(match targets[row].0 {
                1 | 2 => 1,
                3 => 2,
                _ => 0,
            })
        } else {
            [0, 1, 3].iter().position(|&i| contains(legend_rect(i)))
        };
        self.cleaning.highlight(now, group, self.motion_enabled);
        let [in_use, available, cache] = self.cleaning.hover;
        if measured {
            for col_i in 0..cols {
                let cx = gx0 + col_i as f32 * (cell_sz + gap);
                for row_i in 0..rows {
                    let cy = gy0 + row_i as f32 * (cell_h + gap);
                    let occ = self.cleaning.occupancy(col_i * rows + row_i);
                    let lit = available + (in_use - available) * occ;
                    let dim = in_use + available - lit;
                    let base = lerp_color(c_free, c_active, occ);
                    let color = fade_color(lerp_color(base, t.ink, lit), 1. - 0.85 * dim);
                    let dx = cell_sz * 0.07 * lit;
                    let dy = cell_h * 0.07 * lit;
                    let cell = Rect::new(cx + dx, cy + dy, cell_sz - 2. * dx, cell_h - 2. * dy);
                    self.painter.fill_rounded_rect(cell, rad, &color);
                }
            }
        } else {
            self.painter
                .fill_rounded_rect(Rect::new(gx0, gy0, grid_w, grid_h), 10., &t.track);
            self.painter.draw_text(
                "—",
                Rect::new(gx0, gy0, grid_w, grid_h),
                FontStyle::SubFigure,
                TextAlign::Center,
                &t.text_3,
            );
        }
        let (scan_t, scan_alpha) = self.cleaning.scan();
        if scan_alpha > 0. {
            let line_x = gx0 + scan_t * grid_w;
            self.painter.fill_rounded_rect(
                Rect::new(line_x - 1.0, gy0 - 8.0, 2.0, grid_h + 16.0),
                1.0,
                &fade_color(t.accent, scan_alpha),
            );
        }

        // Borderless editorial legend row beneath the Memory Field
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
        for (idx, (lbl, bytes, swatch)) in leg_items.into_iter().enumerate() {
            let leg = legend_rect(idx);
            let (lx, leg_y, w) = (leg.x, leg.y, leg.w);
            let emphasis = match idx {
                0 => in_use,
                1 => available,
                3 => cache,
                _ => 0.,
            };
            if emphasis > 0. {
                self.painter.fill_rounded_rect(
                    Rect::new(lx - 5., leg_y - 3., w + 4., 48.),
                    6.,
                    &fade_color(t.ink, 0.07 * emphasis),
                );
            }
            let mut label_x = lx;
            if let Some(color) = swatch {
                let sw_r = Rect::new(lx, leg_y + 3.0, 10.0, 10.0);
                self.painter.fill_rounded_rect(sw_r, 2.5, &color);
                if idx == 1 {
                    self.painter
                        .stroke_rounded_rect(sw_r, 2.5, 1.0, &fade_color(t.ink, 0.16));
                }
                label_x += 15.0;
            } else if idx == 2 && !wrap_legend {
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
            // GlobalMemoryStatusEx fallback only supplies physical totals;
            // no commit limit means the detailed performance query failed.
            if measured && (idx < 2 || ov.commit_limit_bytes != 0) {
                write_mem_unit(&mut text, bytes, self.byte_unit);
            } else {
                text.push('—');
            }
            if measured && idx == 4 && ov.commit_limit_bytes > 0 && w >= 145. {
                let _ = write!(text, " ({:.0}%)", Fixed::new(commit_pct));
            }
            let style = if self.painter.measure_text_width(&text, FontStyle::SubFigure) + 2.0 <= w {
                FontStyle::SubFigure
            } else {
                FontStyle::BodyMedium
            };
            self.draw_rolling_text(
                idx,
                &text,
                Rect::new(lx, leg_y + 18.0, w, 24.0),
                style,
                TextAlign::Left,
                &t.text_1,
            );
        }

        if group.is_some() && target_row.is_some() {
            self.painter.draw_text(
                velt_core::i18n::choose(
                    "高亮表示关联指标，并非预计释放量",
                    "Related counter, not an estimate.",
                ),
                Rect::new(px, leg_y + legend_extra + 48., left_w, 18.),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        }

        // ── 3. RIGHT COLUMN: What to Clean + Presets + Borderless Checklist + Full-Width Ink Button ──
        let mut ry = right_top_y;

        let preset = self.mem_targets.preset_index();
        let preset_w = if is_en { 78. } else { 60. };
        let preset_total_w = preset_w * 3.0 + 8.0;
        self.painter.draw_text(
            if is_en { "Targets" } else { "清理什么" },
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
        self.draw_paper_segments(
            Rect::new(preset_x, ry, preset_total_w, 28.),
            &[
                (
                    if is_en { "Gentle" } else { "温和" },
                    preset == Some(0),
                    UiAction::ApplyMemPreset(0),
                ),
                (
                    if is_en { "Deep" } else { "深度" },
                    preset == Some(1),
                    UiAction::ApplyMemPreset(1),
                ),
                (
                    if is_en {
                        "Working sets"
                    } else {
                        "仅工作集"
                    },
                    preset == Some(2),
                    UiAction::ApplyMemPreset(2),
                ),
            ],
            allow_hover,
        );
        ry += 34.0;

        let strong_lbl = if is_en { "Strong" } else { "强力" };
        for (row, (idx, name, desc, is_power, checked)) in targets.into_iter().enumerate() {
            let cr = row_rect(row);
            let covered = idx == 1 && self.mem_targets.standby_list;
            let hovered = !covered && target_row == Some(row);
            if hovered {
                self.painter.fill_rounded_rect(cr, 8.0, &t.hover);
            }

            let box_r = Rect::new(rx + 2.0, ry + 15.0, 16.0, 16.0);
            let action = UiAction::ToggleMemTarget(idx);
            let p = self.switch_position(&action, checked || covered);
            let alpha = if covered { 0.5 } else { 1. };
            let ink = fade_color(t.ink, p * alpha);
            self.painter.fill_rounded_rect(box_r, 4., &ink);
            self.painter.stroke_rounded_rect(
                box_r,
                4.,
                1.3,
                &fade_color(
                    t.ink,
                    if hovered {
                        1.
                    } else {
                        (0.28 + 0.72 * p) * alpha
                    },
                ),
            );
            if p > 0. {
                let cx = box_r.x + 8.;
                let cy = box_r.y + 8.;
                let a = (p / 0.35).min(1.);
                self.painter
                    .draw_line(cx - 4., cy, cx - 4. + 3. * a, cy + 3. * a, 1.7, &t.ink_inv);
                if p > 0.35 {
                    let b = (p - 0.35) / 0.65;
                    self.painter.draw_line(
                        cx - 1.,
                        cy + 3.,
                        cx - 1. + 5.5 * b,
                        cy + 3. - 6. * b,
                        1.7,
                        &t.ink_inv,
                    );
                }
            }

            text.clear();
            if covered {
                text.push_str(velt_core::i18n::choose("已包含", "Included"));
            }
            let est_w =
                (self.painter.measure_text_width(&text, FontStyle::SmallMono) + 2.0).max(0.0);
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
            if !covered {
                self.push_hit(cr, action);
            }
            ry += row_h + row_gap;
        }

        // Full-width Solid Ink Clean Button (`Memory.tsx` `h-12 w-full rounded-xl bg-ink`)
        ry += 12.0;
        let btn_r = Rect::new(rx, ry, right_w, 46.0);
        let any_target = !self.mem_targets.is_empty();
        let can_click = any_target && phase == Phase::Idle;
        let bhov = allow_hover && can_click && btn_r.contains(self.hover_pos.0, self.hover_pos.1);
        let hit_button = btn_r;
        let press = self.switch_position(&UiAction::CleanMemoryCustom, bhov && self.mouse_down);
        let inset = 0.0075 * press;
        let btn_r = Rect::new(
            btn_r.x + btn_r.w * inset,
            btn_r.y + btn_r.h * inset,
            btn_r.w * (1. - 2. * inset),
            btn_r.h * (1. - 2. * inset),
        );
        let disabled = !any_target && phase == Phase::Idle;
        let btn_bg = if disabled {
            t.track
        } else if bhov {
            fade_color(t.ink, 0.88)
        } else {
            t.ink
        };
        self.painter.fill_rounded_rect(btn_r, 12.0, &btn_bg);
        {
            let _btn_clip = self.painter.push_clip(btn_r);
            if phase == Phase::Running && self.cleaning.sheen() > 0. {
                let _reveal = self.painter.push_clip(Rect::new(
                    btn_r.x,
                    btn_r.y,
                    btn_r.w * self.cleaning.sheen(),
                    btn_r.h,
                ));
                self.painter
                    .fill_rounded_rect(btn_r, 12., &fade_color(t.ink_inv, 0.18));
            }
            let p = self.cleaning.label();
            // Leave enough space for ascenders and descenders on both moving baselines.
            let travel = 18.;
            for (state, opacity, dy) in [
                (self.cleaning.previous, 1. - p, -travel * p),
                (phase, p, travel * (1. - p)),
            ] {
                if opacity <= 0. {
                    continue;
                }
                let color = fade_color(if disabled { t.text_2 } else { t.ink_inv }, opacity);
                let mut r = Rect::new(btn_r.x, btn_r.y + dy, btn_r.w, btn_r.h);
                text.clear();
                match state {
                    Phase::Running => {
                        text.push_str(velt_core::i18n::choose("正在清理", "Cleaning"))
                    }
                    Phase::Done => {
                        if self.cleaning.freed > 0 {
                            text.push_str(velt_core::i18n::choose("占用净减少 ", "Net decrease: "));
                            write_mem_unit(&mut text, self.cleaning.freed, self.byte_unit);
                        } else {
                            text.push_str(ms.trimmed_label);
                        }
                        let tw = self
                            .painter
                            .measure_text_width(&text, FontStyle::BodyMedium);
                        self.draw_checkmark(r.x + (r.w - tw) * 0.5 - 6., r.y + r.h * 0.5, &color);
                        r.x += 9.;
                    }
                    Phase::Idle if !any_target => text.push_str(velt_core::i18n::choose(
                        "先选择要清理的内容",
                        "Pick something to clean",
                    )),
                    Phase::Idle => text.push_str(velt_core::i18n::choose(
                        "清理所选项目",
                        "Clean selected items",
                    )),
                }
                self.painter
                    .draw_text(&text, r, FontStyle::BodyMedium, TextAlign::Center, &color);
            }
        }
        if can_click {
            self.push_hit(hit_button, UiAction::CleanMemoryCustom);
        }

        // ── 4. BOTTOM TWO-COLUMN SECTION: Auto-Clean (left) & Recent History (right) ──
        #[cfg(feature = "plus")]
        crate::plus::pages::draw_memory_list_strip(
            self,
            rx,
            right_top_y + right_base_h + 12.0,
            right_w,
            body,
        );
        let bottom_top = top_y + top_block_h + 40.0;
        let left_w = if split_bottom { left_w } else { pw };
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
        self.draw_paper_segments(
            Rect::new(px + left_w - tb_total, ay + 14., tb_total, 28.),
            &thresh_opts.map(|(v, label)| {
                (
                    label,
                    self.auto_clean_mem_threshold == v,
                    UiAction::SetAutoCleanThreshold(v),
                )
            }),
            allow_hover,
        );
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
            if !any_target && self.auto_clean_interval_mins.is_some() {
                velt_core::i18n::choose("已暂停 · 请先选择清理项目", "Paused · Select items first")
            } else {
                ms.auto_interval_desc
            },
            Rect::new(px, ay + 29.0, (left_w - ib_total - 12.0).max(80.0), 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.draw_paper_segments(
            Rect::new(px + left_w - ib_total, ay + 14., ib_total, 28.),
            &int_opts.map(|(v, label)| {
                (
                    label,
                    self.auto_clean_interval_mins == v,
                    UiAction::SetAutoCleanInterval(v),
                )
            }),
            allow_hover,
        );
        ay += 56.0;
        self.painter
            .draw_line(px, ay + 0.5, px + left_w, ay + 0.5, 1.0, &t.border);

        // Recent Clean Logs (`Memory.tsx` right bottom column)
        let log_x = if split_bottom { rx } else { px };
        let log_w = if split_bottom { right_w } else { pw };
        let mut ly = if split_bottom { bottom_top } else { ay + 28.0 };

        self.painter.draw_text(
            ms.section_recent,
            Rect::new(log_x, ly, log_w, 18.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        if self.mem_session_freed_bytes > 0 {
            text.clear();
            text.push_str(if is_en {
                "Total decreases: "
            } else {
                "累计净减少 "
            });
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
                    self.cleaning.log_progress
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
                    Rect::new(log_x, row_y, time_w + 4.0, 44.0),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &c_primary,
                );
                self.painter.draw_text(
                    entry.trigger,
                    Rect::new(log_x + time_w + 10.0, row_y, 72.0, 44.0),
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
                    Rect::new(pct_x, row_y, 82.0, 44.0),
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
                    Rect::new(log_x + log_w - freed_w, row_y, freed_w, 44.0),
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
    }
}
