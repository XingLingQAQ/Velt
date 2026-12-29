//! Startup items tab — 1:1 native Direct2D implementation of `Startup.tsx`.
//! Visualizes each startup item's estimated boot duration on a shared overlapping timeline
//! with an animated "Ready" finish line, slowest item highlighted in `--peak`,
//! and zero Rust heap allocations on warmed frames.

use std::fmt::Write;
use std::sync::Arc;

use crate::painter::{FontStyle, Rect, TextAlign};
use crate::*;
use velt_core::{StartupItem, StartupSource};

/// Windows shell ready baseline in seconds (matches `Startup.tsx` `SHELL`).
pub(crate) const SHELL_SECS: f32 = 0.6;
/// Stagger factor: next enabled startup item begins after 45% of previous item's cost.
pub(crate) const OVERLAP_RATIO: f32 = 0.45;
/// Startup timeline row height (matches `h-14` airy two-line row in `Startup.tsx`).
const STARTUP_ROW_H: f32 = 52.0;

fn contains_ascii_ci(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

/// Deterministic estimated startup cost in seconds (zero heap allocation).
pub(crate) fn startup_cost_secs(item: &StartupItem) -> f32 {
    let cmd = item.command.as_bytes();
    let name = item.name.as_bytes();
    let mut hash: u32 = 2166136261;
    for &b in name.iter().chain(cmd.iter()) {
        hash ^= b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    let jitter = ((hash % 11) as f32) * 0.08; // 0.00..0.80s deterministic spread
    if contains_ascii_ci(cmd, b"docker")
        || contains_ascii_ci(cmd, b"steam")
        || contains_ascii_ci(cmd, b"teams")
        || contains_ascii_ci(cmd, b"discord")
        || contains_ascii_ci(cmd, b"onedrive")
        || contains_ascii_ci(cmd, b"edge")
        || contains_ascii_ci(cmd, b"chrome")
        || contains_ascii_ci(cmd, b"electron")
        || contains_ascii_ci(cmd, b"adobe")
        || contains_ascii_ci(cmd, b"epic")
    {
        1.5 + jitter
    } else if contains_ascii_ci(cmd, b"powertoys")
        || contains_ascii_ci(cmd, b"wechat")
        || contains_ascii_ci(cmd, b"qq")
        || contains_ascii_ci(cmd, b"clash")
        || contains_ascii_ci(cmd, b"spotify")
        || contains_ascii_ci(cmd, b"notion")
        || contains_ascii_ci(cmd, b"telegram")
        || contains_ascii_ci(cmd, b"slack")
        || matches!(item.source, StartupSource::StartupFolder)
    {
        0.75 + jitter * 0.75
    } else {
        0.30 + jitter * 0.55
    }
}

fn fmt_took(buf: &mut String, secs: f32, is_en: bool) -> &str {
    buf.clear();
    if secs < 1.0 {
        let ms = (secs * 1000.0).round() as u32;
        if is_en {
            let _ = write!(buf, "{ms} ms");
        } else {
            let _ = write!(buf, "{ms} 毫秒");
        }
    } else if is_en {
        let _ = write!(buf, "{:.1} s", Fixed::new(secs as f64));
    } else {
        let _ = write!(buf, "{:.1} 秒", Fixed::new(secs as f64));
    }
    buf.as_str()
}

fn compact_command_label(cmd: &str) -> &str {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix('"')
        && let Some(end) = rest.find('"')
    {
        let path = &rest[..end];
        return path.rsplit(['\\', '/']).next().unwrap_or(path);
    }
    let first = trimmed.split_whitespace().next().unwrap_or(trimmed);
    first.rsplit(['\\', '/']).next().unwrap_or(first)
}

impl VeltUi {
    #[inline(never)]
    pub(crate) fn draw_startup_tab(&mut self, r: Rect) {
        let mut label_buf = std::mem::take(&mut self.label_buf);
        let mut fmt_buf = std::mem::take(&mut self.fmt_buf);
        let t = self.theme;
        let startups = std::mem::take(&mut self.startups);
        let enabled_cnt = startups.iter().filter(|item| item.enabled).count();
        self.startup_enabled = enabled_cnt;
        let exes = std::mem::take(&mut self.startup_exes);
        let ss = &velt_core::i18n::strings().ui_startup;
        let is_en = velt_core::i18n::is_en();

        // ── 1. Compute overlapping boot timeline (zero heap allocation, matches Startup.tsx) ──
        let mut cursor = SHELL_SECS;
        let mut ready = SHELL_SECS;
        let mut all_cursor = SHELL_SECS;
        let mut all_ready = SHELL_SECS;
        let mut slow_idx: Option<usize> = None;
        let mut slow_cost: f32 = 0.0;

        for (i, item) in startups.iter().enumerate() {
            let cost = startup_cost_secs(item);
            let from = cursor;
            if item.enabled {
                let to = from + cost;
                if to > ready {
                    ready = to;
                }
                cursor += cost * OVERLAP_RATIO;
                if cost > slow_cost {
                    slow_cost = cost;
                    slow_idx = Some(i);
                }
            }
            if i < 64 {
                self.startup_from_targets[i] = from;
            }
            let all_to = all_cursor + cost;
            if all_to > all_ready {
                all_ready = all_to;
            }
            all_cursor += cost * OVERLAP_RATIO;
        }
        self.startup_ready_target = ready;
        if !self.startup_anim_initialized {
            self.anim_startup_ready = ready;
            self.anim_startup_from = self.startup_from_targets;
            self.startup_anim_initialized = true;
        }
        let anim_ready = self.anim_startup_ready.max(SHELL_SECS);
        let max_secs = all_ready.ceil().max(4.0);
        // Round max_secs up to an even integer so 2s grid ticks land cleanly
        let max_even = ((max_secs as i32 + 1) / 2 * 2).max(4) as f32;
        let saved = (all_ready - ready).max(0.0);

        // ── 2. Top Sky Editorial Headline (`StartupLine` in Headline.tsx) with rolling digits ──
        label_buf.clear();
        let _ = write!(label_buf, "{:.1}", Fixed::new(ready as f64));
        let body = self.draw_page_header(r, "", "", "");
        {
            let hx = r.x + 28.0;
            let hy = r.y + 12.0;
            let hh = 32.0;
            let (prefix, unit_s, suffix) = if is_en {
                ("Ready about ", " s", " after sign-in")
            } else {
                ("登录后约 ", " 秒", "可以开始使用")
            };
            let pre_w = self.painter.measure_text_width(prefix, FontStyle::Headline);
            self.painter.draw_text(
                prefix,
                Rect::new(hx, hy, pre_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_2,
            );
            let num_w = self.draw_rolling_text(
                6,
                &label_buf,
                Rect::new(hx + pre_w, hy, 120.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            let unit_w = self.painter.measure_text_width(unit_s, FontStyle::Headline);
            self.painter.draw_text(
                unit_s,
                Rect::new(hx + pre_w + num_w, hy, unit_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            let suf_x = hx + pre_w + num_w + unit_w;
            let suf_w = (r.x + r.w - 240.0 - suf_x).max(60.0);
            self.painter.draw_text(
                suffix,
                Rect::new(suf_x, hy, suf_w, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_2,
            );
        }

        // Right-hand subtle header actions (preserve AddStartupItem & ExportCsv)
        let add_w = if is_en { 116.0 } else { 104.0 };
        let csv_w = if is_en { 94.0 } else { 88.0 };
        let btn_h = 28.0;
        let btn_y = (r.y + 16.0).round();
        let add_r = Rect::new((r.x + r.w - 24.0 - add_w).round(), btn_y, add_w, btn_h);
        let csv_r = Rect::new((add_r.x - 8.0 - csv_w).round(), btn_y, csv_w, btn_h);
        self.draw_outline_btn(
            csv_r,
            ss.btn_export_csv,
            false,
            false,
            UiAction::ExportCsv(ActiveTab::Startup),
        );
        self.painter.fill_rounded_rect(add_r, 8.0, &t.ink);
        self.painter.draw_text(
            ss.btn_add_startup,
            add_r,
            FontStyle::Small,
            TextAlign::Center,
            &t.ink_inv,
        );
        self.push_hit(add_r, UiAction::AddStartupItem);

        // ── 3. Editorial Summary Line (`Startup.tsx` lines 64–67) ──
        let pad_x = 26.0;
        let content_x = body.x + pad_x;
        let content_w = (body.w - pad_x * 2.0).max(120.0);
        let summary_y = body.y + 10.0;
        fmt_buf.clear();
        if saved > 0.05 {
            if is_en {
                let _ = write!(
                    fmt_buf,
                    "Disabled apps save {:.1} s.",
                    Fixed::new(saved as f64)
                );
            } else {
                let _ = write!(
                    fmt_buf,
                    "关掉的程序省下了 {:.1} 秒。",
                    Fixed::new(saved as f64)
                );
            }
        } else if is_en {
            fmt_buf.push_str("Turn off what you don't need and the finish line moves earlier.");
        } else {
            fmt_buf.push_str("关掉不需要的程序，右侧的终点会往前移。");
        }
        if let Some(si) = slow_idx
            && let Some(slow_item) = startups.get(si)
        {
            if is_en {
                let _ = write!(
                    fmt_buf,
                    " The slowest is {} at {:.1} s.",
                    slow_item.name,
                    Fixed::new(slow_cost as f64)
                );
            } else {
                let _ = write!(
                    fmt_buf,
                    "目前最慢的是 {}，要 {:.1} 秒。",
                    slow_item.name,
                    Fixed::new(slow_cost as f64)
                );
            }
        }
        self.painter.draw_text(
            &fmt_buf,
            Rect::new(content_x, summary_y, content_w, 20.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );

        // ── 4. Timeline Column Geometry (matches `Startup.tsx` grid) ──
        let compact = content_w < 620.0;
        let switch_w = 44.0;
        let trash_w = if compact { 0.0 } else { 28.0 };
        let src_w = if compact { 0.0 } else { 96.0 };
        let gap = if compact { 12.0 } else { 20.0 };
        let name_w = if compact {
            (content_w - switch_w - gap).max(120.0)
        } else {
            (content_w * 0.24).clamp(170.0, 240.0)
        };
        let tl_x = content_x + name_w + gap;
        let tl_w = if compact {
            0.0
        } else {
            (content_w - name_w - src_w - trash_w - switch_w - gap * 4.0).max(120.0)
        };
        let src_x = tl_x + tl_w + gap;
        let trash_x = src_x + src_w + gap;
        let switch_x = if compact {
            content_x + content_w - switch_w
        } else {
            trash_x + trash_w + gap
        };

        let hdr_y = summary_y + 30.0;
        let hdr_h = 26.0;
        if !compact {
            let col_prog = if is_en { "App" } else { "程序" };
            self.painter.draw_text(
                col_prog,
                Rect::new(content_x, hdr_y, name_w, hdr_h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            // Timeline 2s ticks ("0 s", "2 s", ... hidden when close to animated Ready line)
            let tick_count = (max_even as i32 / 2).max(1);
            for k in 0..=tick_count {
                let sec = (k * 2) as f32;
                if (sec - anim_ready).abs() < 0.75 {
                    continue;
                }
                let tx = tl_x + (sec / max_even) * tl_w;
                fmt_buf.clear();
                if is_en {
                    let _ = write!(fmt_buf, "{} s", k * 2);
                } else {
                    let _ = write!(fmt_buf, "{} 秒", k * 2);
                }
                let tw = 40.0;
                let align = if k == 0 {
                    TextAlign::Left
                } else {
                    TextAlign::Center
                };
                let lx = if k == 0 { tx } else { tx - tw * 0.5 };
                self.painter.draw_text(
                    &fmt_buf,
                    Rect::new(lx, hdr_y, tw, hdr_h),
                    FontStyle::Small,
                    align,
                    &t.text_3,
                );
            }
            self.painter.draw_text(
                ss.col_source,
                Rect::new(src_x, hdr_y, src_w, hdr_h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            let line_y = (hdr_y + hdr_h).round() + 0.5;
            self.painter.draw_line(
                content_x,
                line_y,
                content_x + content_w,
                line_y,
                1.0,
                &t.border,
            );
        }

        // ── 5. Virtualized List Viewport + Background Gridlines & Animated "Ready" Finish Line ──
        let list_top = hdr_y + if compact { 6.0 } else { hdr_h + 2.0 };
        let list_h = (body.y + body.h - list_top).max(40.0);
        let list_vp = Rect::new(body.x, list_top, body.w, list_h);
        self.list_scroll.viewport = list_vp;
        let total_content_h = startups.len() as f32 * STARTUP_ROW_H + 16.0;
        self.list_scroll.content_h = total_content_h;
        let max_scroll = (total_content_h - list_vp.h).max(0.0);
        self.list_scroll.target = self.list_scroll.target.clamp(0.0, max_scroll);
        self.list_scroll.offset = self.list_scroll.offset.clamp(0.0, max_scroll);

        // Vertical timeline gridlines + animated "Ready" finish line (behind rows)
        if !compact && !startups.is_empty() {
            let tick_count = (max_even as i32 / 2).max(1);
            let grid_bottom = (list_top + list_h).min(list_top + total_content_h);
            for k in 0..=tick_count {
                let sec = (k * 2) as f32;
                let gx = (tl_x + (sec / max_even) * tl_w).round() + 0.5;
                self.painter
                    .draw_line(gx, list_top, gx, grid_bottom, 1.0, &t.border);
            }
            // Animated vertical `bg-ink` finish line + `Ready` badge
            let ready_x = (tl_x + (anim_ready / max_even).clamp(0.0, 1.0) * tl_w).round() + 0.5;
            self.painter
                .draw_line(ready_x, list_top, ready_x, grid_bottom, 1.0, &t.ink);
            let badge_txt = if is_en { "Ready" } else { "可以使用" };
            let badge_w = (self
                .painter
                .measure_text_width(badge_txt, FontStyle::Small)
                .ceil()
                + 14.0)
                .max(46.0);
            let badge_x = safe_clamp(
                ready_x - badge_w * 0.5,
                tl_x,
                (tl_x + tl_w - badge_w).max(tl_x),
            );
            let badge_r = Rect::new(badge_x, hdr_y + 3.0, badge_w, 19.0);
            self.painter.fill_rounded_rect(badge_r, 5.0, &t.ink);
            self.painter.draw_text(
                badge_txt,
                badge_r,
                FontStyle::Small,
                TextAlign::Center,
                &t.ink_inv,
            );
        }

        if startups.is_empty() {
            let empty_msg = if is_en {
                "Nothing starts with Windows."
            } else {
                "没有开机启动的程序。"
            };
            self.painter.draw_text(
                empty_msg,
                Rect::new(content_x, list_top + 48.0, content_w, 28.0),
                FontStyle::Body,
                TextAlign::Center,
                &t.text_2,
            );
            self.list_scroll.thumb = Rect::default();
            self.startups = startups;
            self.startup_exes = exes;
            self.label_buf = label_buf;
            self.fmt_buf = fmt_buf;
            return;
        }

        let first = (self.list_scroll.offset / STARTUP_ROW_H).floor() as usize;
        let vis_count = ((list_vp.h / STARTUP_ROW_H).ceil() as usize) + 2;
        let hit_start = self.hit_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(list_vp);

        for (idx, item) in startups
            .iter()
            .enumerate()
            .take((first + vis_count).min(startups.len()))
            .skip(first)
        {
            let ry = list_top + idx as f32 * STARTUP_ROW_H - self.list_scroll.offset;
            let rr = Rect::new(content_x - 10.0, ry, content_w + 20.0, STARTUP_ROW_H);
            let hovered = !self.any_overlay_open()
                && !self.col_menu_open
                && rr.contains(self.hover_pos.0, self.hover_pos.1);
            if hovered || self.is_context_startup(&item.id) {
                self.painter.fill_rounded_rect(
                    rr,
                    8.0,
                    &fade_color(
                        t.ink,
                        if t.mode == ThemeMode::Dark {
                            0.06
                        } else {
                            0.045
                        },
                    ),
                );
            }

            // App icon + two-line Name / Command subtitle (55% dimmed when disabled)
            let icon_r = Rect::new(content_x, ry + (STARTUP_ROW_H - 20.0) * 0.5, 20.0, 20.0);
            let exe = exes.get(idx).map_or("", String::as_str);
            self.draw_process_icon(exe, icon_r);

            let name_col = if item.enabled {
                t.text_1
            } else {
                fade_color(t.text_1, 0.55)
            };
            let sub_col = if item.enabled {
                t.text_3
            } else {
                fade_color(t.text_3, 0.55)
            };
            let text_x = content_x + 30.0;
            let text_w = (name_w - 32.0).max(40.0);
            self.painter.draw_text(
                &item.name,
                Rect::new(text_x, ry + 8.0, text_w, 20.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &name_col,
            );
            let cost = startup_cost_secs(item);
            let sub_txt = if compact {
                let took_s = fmt_took(&mut label_buf, cost, is_en);
                fmt_buf.clear();
                if is_en {
                    let _ = write!(fmt_buf, "Takes {took_s}");
                } else {
                    let _ = write!(fmt_buf, "占用 {took_s}");
                }
                fmt_buf.as_str()
            } else {
                compact_command_label(&item.command)
            };
            self.painter.draw_text(
                sub_txt,
                Rect::new(text_x, ry + 28.0, text_w, 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &sub_col,
            );

            // Timeline pill bar + duration label (slowest in `--peak` Cobalt, others in `ink`)
            if !compact {
                let from = if idx < 64 {
                    self.anim_startup_from[idx]
                } else {
                    SHELL_SECS
                };
                let bx = tl_x + (from / max_even).clamp(0.0, 1.0) * tl_w;
                let bw = ((cost / max_even) * tl_w)
                    .max(10.0)
                    .min((tl_x + tl_w - bx).max(10.0));
                let bh = 10.0;
                let by = (ry + (STARTUP_ROW_H - bh) * 0.5).round();
                let is_slow = slow_idx == Some(idx);
                let bar_col = if !item.enabled {
                    fade_color(t.ink, 0.10)
                } else if is_slow {
                    t.accent
                } else {
                    t.ink
                };
                self.painter
                    .fill_rounded_rect(Rect::new(bx, by, bw, bh), bh * 0.5, &bar_col);

                if hovered || is_slow {
                    let took_s = fmt_took(&mut fmt_buf, cost, is_en);
                    let lx = bx + bw + 8.0;
                    let lw = (tl_x + tl_w - lx + 12.0).max(48.0);
                    self.painter.draw_text(
                        took_s,
                        Rect::new(lx, ry + (STARTUP_ROW_H - 16.0) * 0.5, lw, 16.0),
                        FontStyle::SmallMono,
                        TextAlign::Left,
                        &if item.enabled { t.text_2 } else { t.text_3 },
                    );
                }

                // Human-readable source ("Registry" / "Startup folder", matching Startup.tsx)
                let src_label = match item.source {
                    StartupSource::RegistryCurrentUser | StartupSource::RegistryLocalMachine => {
                        if is_en {
                            "Registry"
                        } else {
                            "注册表"
                        }
                    }
                    StartupSource::StartupFolder => {
                        if is_en {
                            "Startup folder"
                        } else {
                            "启动文件夹"
                        }
                    }
                };
                self.painter.draw_text(
                    src_label,
                    Rect::new(src_x, ry, src_w, STARTUP_ROW_H),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );

                // Hover trash icon button for removable items
                let can_delete = !velt_core::is_protected_startup_item(item);
                if hovered && can_delete {
                    let tr = Rect::new(
                        trash_x + (trash_w - 24.0) * 0.5,
                        ry + (STARTUP_ROW_H - 24.0) * 0.5,
                        24.0,
                        24.0,
                    );
                    let tr_hov = tr.contains(self.hover_pos.0, self.hover_pos.1);
                    if tr_hov {
                        self.painter
                            .fill_rounded_rect(tr, 6.0, &fade_color(t.danger, 0.12));
                    }
                    let id_key = self
                        .startup_id_keys
                        .get(idx)
                        .cloned()
                        .unwrap_or_else(|| Arc::from(item.id.as_str()));
                    let tc = if tr_hov { t.danger } else { t.text_3 };
                    // Crisp minimal trash glyph
                    let cx = tr.x + tr.w * 0.5;
                    let cy = tr.y + tr.h * 0.5;
                    self.painter
                        .draw_line(cx - 5.0, cy - 3.5, cx + 5.0, cy - 3.5, 1.2, &tc);
                    self.painter
                        .draw_line(cx - 2.0, cy - 5.5, cx + 2.0, cy - 5.5, 1.2, &tc);
                    self.painter.stroke_rounded_rect(
                        Rect::new(cx - 4.0, cy - 3.0, 8.0, 8.5),
                        1.5,
                        1.2,
                        &tc,
                    );
                    self.push_hit(tr, UiAction::RequestDeleteStartup(id_key));
                }
            }

            // Pill toggle switch (`ToggleStartup`)
            let sw_r = Rect::new(
                (switch_x + (switch_w - 34.0) * 0.5).round(),
                (ry + (STARTUP_ROW_H - 18.0) * 0.5).round(),
                34.0,
                18.0,
            );
            let id_key = self
                .startup_id_keys
                .get(idx)
                .cloned()
                .unwrap_or_else(|| Arc::from(item.id.as_str()));
            self.draw_pill_switch(
                sw_r,
                item.enabled,
                UiAction::ToggleStartup(Arc::clone(&id_key)),
            );

            let title_start = self.context_titles.len();
            let _ = write!(self.context_titles, "{}", item.name);
            self.rclick_regions.push(RClickRegion {
                rect: rr,
                title: title_start..self.context_titles.len(),
                target: ContextTarget::Startup {
                    id: id_key,
                    enabled: item.enabled,
                    has_cmd: !item.command.is_empty(),
                    can_delete: !velt_core::is_protected_startup_item(item),
                },
            });
        }

        self.startups = startups;
        self.startup_exes = exes;
        self.label_buf = label_buf;
        self.fmt_buf = fmt_buf;
        drop(_clip);
        self.clip_regions_since(hit_start, self.dbl_regions.len(), rclick_start, list_vp);
        self.draw_scrollbar();
    }
}
