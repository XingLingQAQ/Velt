//! Startup registrations, commands, sources and enablement. No boot timing is inferred.

use std::fmt::Write;
use std::sync::Arc;

use crate::painter::{FontStyle, Rect, TextAlign};
use crate::*;
use velt_core::StartupSource;
const STARTUP_ROW_H: f32 = 52.0;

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

        let body = self.draw_page_header(r, "", "", "");
        let title = velt_core::i18n::choose("启动应用 · 已启用 ", "Startup apps · Enabled ");
        let title_w = self.painter.measure_text_width(title, FontStyle::Headline);
        self.painter.draw_text(
            title,
            Rect::new(r.x + 26.0, r.y + 12.0, title_w + 4.0, 32.0),
            FontStyle::Headline,
            TextAlign::Left,
            &t.text_1,
        );
        let count = format_text(
            &mut label_buf,
            format_args!("{enabled_cnt}/{}", startups.len()),
        );
        self.draw_rolling_text(
            6,
            count,
            Rect::new(r.x + 26.0 + title_w, r.y + 12.0, 150.0, 32.0),
            FontStyle::Headline,
            TextAlign::Left,
            &t.text_1,
        );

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
        self.painter.draw_text(
            velt_core::i18n::choose(
                "当前用户和本机 Run 项、当前用户启动文件夹 · 启动影响未测量",
                "User and machine Run keys, user Startup folder · Impact not measured",
            ),
            Rect::new(content_x, summary_y, content_w, 20.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );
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
            self.painter.draw_text(
                velt_core::i18n::choose("启动命令", "Command"),
                Rect::new(tl_x, hdr_y, tl_w, hdr_h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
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

        // ── 5. Virtualized List Viewport ──
        let list_top = hdr_y + if compact { 6.0 } else { hdr_h + 2.0 };
        let list_h = (body.y + body.h - list_top).max(40.0);
        let list_vp = Rect::new(body.x, list_top, body.w, list_h);
        self.list_scroll.viewport = list_vp;
        let total_content_h = startups.len() as f32 * STARTUP_ROW_H + 16.0;
        self.list_scroll.content_h = total_content_h;
        let max_scroll = (total_content_h - list_vp.h).max(0.0);
        self.list_scroll.target = self.list_scroll.target.clamp(0.0, max_scroll);
        self.list_scroll.offset = self.list_scroll.offset.clamp(0.0, max_scroll);

        if startups.is_empty() {
            let empty_msg = if is_en {
                "No items found in these locations."
            } else {
                "在这些位置未发现启动项。"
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
            let source = match item.source {
                StartupSource::RegistryCurrentUser => "HKCU Run",
                StartupSource::RegistryLocalMachine => "HKLM Run",
                StartupSource::StartupFolder => {
                    velt_core::i18n::choose("启动文件夹", "Startup folder")
                }
            };
            let sub = if compact {
                format_text(
                    &mut fmt_buf,
                    format_args!("{source} · {}", compact_command_label(&item.command)),
                )
            } else {
                compact_command_label(&item.command)
            };
            self.painter.draw_text(
                sub,
                Rect::new(text_x, ry + 28.0, text_w, 17.0),
                FontStyle::Small,
                TextAlign::Left,
                &sub_col,
            );
            if !compact {
                self.painter.draw_text(
                    &item.command,
                    Rect::new(tl_x, ry, tl_w, STARTUP_ROW_H),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &t.text_2,
                );
                self.painter.draw_text(
                    source,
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
