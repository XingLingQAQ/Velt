//! Windows services tab (`Services.tsx` + `Headline.tsx` 1:1 native rewrite).

use std::fmt::Write;
use std::sync::Arc;

use crate::components::widgets;
use crate::painter::{FontStyle, Rect, TextAlign, UiGlyph};
use crate::theme::ThemeMode;
use crate::*;
use velt_core::{ServiceInfo, ServiceStartType, ServiceStatus};
use velt_state::AppState;

#[inline]
fn service_is_missed(s: &ServiceInfo) -> bool {
    matches!(
        s.start_type,
        ServiceStartType::Auto | ServiceStartType::AutoDelayed
    ) && s.status == ServiceStatus::Stopped
}

impl VeltUi {
    #[inline(never)]
    pub(crate) fn draw_services_tab(&mut self, r: Rect, state: &AppState) {
        let mut label_buf = std::mem::take(&mut self.label_buf);
        let t = self.theme;
        let is_dark = t.mode == ThemeMode::Dark;
        let svs = &velt_core::i18n::strings().ui_services;
        let is_en = velt_core::i18n::is_en();

        let filter = self.service_filter.min(3);
        if !self.svc_cache_key.as_ref().is_some_and(|k| {
            (k.0, k.1, k.2.as_str()) == (self.services.len(), filter, state.search_query.as_str())
        }) {
            let skey = (self.services.len(), filter, state.search_query.clone());
            let mut running = 0usize;
            let mut stopped = 0usize;
            let mut missed = 0usize;
            for s in &self.services {
                match s.status {
                    ServiceStatus::Running => running += 1,
                    ServiceStatus::Stopped => stopped += 1,
                    _ => {}
                }
                if service_is_missed(s) {
                    missed += 1;
                }
            }
            self.cached_svc_running = running;
            self.cached_svc_stopped = stopped;
            self.cached_svc_missed = missed;

            self.cached_svc_indices.clear();
            for (i, s) in self.services.iter().enumerate() {
                let pass_filter = match filter {
                    1 => s.status == ServiceStatus::Running,
                    2 => s.status == ServiceStatus::Stopped,
                    3 => service_is_missed(s),
                    _ => true,
                };
                if pass_filter && velt_state::service_matches_query(s, &state.search_query) {
                    self.cached_svc_indices.push(i);
                }
            }
            // Pin needs-attention (missed auto-start) services to the top (Services.tsx)
            self.cached_svc_indices.sort_by_key(|&i| {
                if service_is_missed(&self.services[i]) {
                    0u8
                } else {
                    1u8
                }
            });
            self.svc_cache_key = Some(skey);
        }
        let matching_indices = std::mem::take(&mut self.cached_svc_indices);

        let total_svcs = self.services.len();
        let running = self.cached_svc_running;
        let stopped = self.cached_svc_stopped;
        let missed = self.cached_svc_missed;

        // ── 1. Sky Headline (`Headline.tsx` `ServicesLine`) ──
        let body = self.draw_page_header(r, "", "", "");
        {
            let hx = r.x + 28.0;
            let hy = r.y + 12.0;
            let hh = 32.0;
            label_buf.clear();
            let _ = write!(label_buf, "{running}");
            let n1_w = self.draw_rolling_text(
                6,
                &label_buf,
                Rect::new(hx, hy, 96.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            let s1 = if is_en { " services" } else { " 个服务" };
            let s1_w = self.painter.measure_text_width(s1, FontStyle::Headline);
            self.painter.draw_text(
                s1,
                Rect::new(hx + n1_w, hy, s1_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            let run_tail = if missed > 0 {
                if is_en { " running, " } else { "在运行，" }
            } else if is_en {
                " running"
            } else {
                "在运行"
            };
            let rt_w = self
                .painter
                .measure_text_width(run_tail, FontStyle::Headline);
            let mut cur_x = hx + n1_w + s1_w;
            self.painter.draw_text(
                run_tail,
                Rect::new(cur_x, hy, rt_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_2,
            );
            cur_x += rt_w;

            if missed > 0 {
                label_buf.clear();
                let _ = write!(label_buf, "{missed}");
                let n2_w = self.draw_rolling_text(
                    7,
                    &label_buf,
                    Rect::new(cur_x, hy, 72.0, hh),
                    FontStyle::Headline,
                    TextAlign::Left,
                    &t.text_1,
                );
                cur_x += n2_w;
                if !is_en {
                    let ge = " 个";
                    let ge_w = self.painter.measure_text_width(ge, FontStyle::Headline);
                    self.painter.draw_text(
                        ge,
                        Rect::new(cur_x, hy, ge_w + 4.0, hh),
                        FontStyle::Headline,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    cur_x += ge_w;
                }
                let miss_tail = if is_en {
                    " should be but aren't"
                } else {
                    "该启动却没启动"
                };
                self.painter.draw_text(
                    miss_tail,
                    Rect::new(cur_x, hy, (r.x + r.w - 130.0 - cur_x).max(60.0), hh),
                    FontStyle::Headline,
                    TextAlign::Left,
                    &t.text_2,
                );
            }
        }

        // Subtle right-aligned Export CSV button in header row
        let csv_w = if is_en { 96.0 } else { 88.0 };
        self.draw_page_header_actions(
            r.x + r.w - 26.0,
            r.y + 14.0,
            28.0,
            None,
            &[(svs.btn_export_csv, csv_w)],
            &mut |_| UiAction::ExportCsv(ActiveTab::Services),
        );

        // ── 2. Sticky Filter Tabs (`Services.tsx` `<Tabs>`) ──
        let pad_x = 26.0;
        let content_x = body.x + pad_x;
        let content_w = (body.w - pad_x * 2.0).max(160.0);
        let tab_bar_h = 40.0;
        let tab_bar_y = body.y;
        let allow_hover = !self.any_overlay_open() && !self.col_menu_open;

        let tabs: [(u8, &str, usize); 4] = if is_en {
            [
                (0, "All", total_svcs),
                (1, "Running", running),
                (2, "Stopped", stopped),
                (3, "Needs attention", missed),
            ]
        } else {
            [
                (0, "全部", total_svcs),
                (1, "运行中", running),
                (2, "已停止", stopped),
                (3, "需留意", missed),
            ]
        };

        let mut tx = content_x - 8.0;
        let mut target_gx = content_x;
        let mut target_gw = 48.0;
        for (idx, lbl, count) in tabs {
            let active = filter == idx;
            let style = if active {
                FontStyle::BodyMedium
            } else {
                FontStyle::Body
            };
            let lbl_w = self.painter.measure_text_width(lbl, style);
            label_buf.clear();
            let _ = write!(label_buf, "{count}");
            let cnt_w = self
                .painter
                .measure_text_width(&label_buf, FontStyle::SmallMono);
            let tab_w = (lbl_w + 5.0 + cnt_w + 18.0).ceil();
            let tab_r = Rect::new(tx, tab_bar_y + 4.0, tab_w, 32.0);
            let hov = allow_hover && tab_r.contains(self.hover_pos.0, self.hover_pos.1);

            let fg = if active || hov { t.text_1 } else { t.text_2 };
            let cnt_col = if active { t.text_2 } else { t.text_3 };
            self.painter.draw_text(
                lbl,
                Rect::new(tab_r.x + 9.0, tab_r.y, lbl_w + 2.0, tab_r.h),
                style,
                TextAlign::Left,
                &fg,
            );
            self.painter.draw_text(
                &label_buf,
                Rect::new(
                    tab_r.x + 9.0 + lbl_w + 5.0,
                    tab_r.y + 1.0,
                    cnt_w + 4.0,
                    tab_r.h,
                ),
                FontStyle::SmallMono,
                TextAlign::Left,
                &cnt_col,
            );
            widgets::push_hit(
                &mut self.hit_regions,
                tab_r,
                UiAction::SetServiceFilter(idx),
            );
            if active {
                target_gx = tab_r.x + 9.0;
                target_gw = lbl_w + 5.0 + cnt_w;
            }
            tx += tab_w + 4.0;
        }

        // Bottom hairline under filter tabs
        let bar_line_y = (tab_bar_y + tab_bar_h - 0.5).floor() + 0.5;
        self.painter.draw_line(
            content_x,
            bar_line_y,
            content_x + content_w,
            bar_line_y,
            1.0,
            &t.border,
        );

        // Animated ink underline indicator (stepped smoothly by `tick_animations`)
        self.svc_tab_glider_target = (target_gx, target_gw);
        let gx = *self.svc_tab_glider_x.get_or_insert(target_gx);
        let gw = *self.svc_tab_glider_w.get_or_insert(target_gw);
        self.painter.fill_rounded_rect(
            Rect::new(
                gx.round(),
                tab_bar_y + tab_bar_h - 2.0,
                gw.round().max(12.0),
                2.0,
            ),
            1.0,
            &t.ink,
        );

        // ── 3. Virtualized Airy Service Rows (`Services.tsx` 56px rows) ──
        let list_top = tab_bar_y + tab_bar_h;
        let list_h = (body.y + body.h - list_top).max(1.0);
        let row_h = 56.0_f32;
        let top_pad = 6.0_f32;
        let bottom_pad = 24.0_f32;
        let total_h = top_pad + matching_indices.len() as f32 * row_h + bottom_pad;

        self.list_scroll.viewport = Rect::new(body.x, list_top, body.w, list_h);
        self.list_scroll.content_h = total_h;
        self.list_scroll.clamp(list_h, total_h);
        let scroll_y = self.list_scroll.offset;

        let compact = content_w < 560.0;
        let wide = content_w >= 960.0;
        let mark_w = 24.0;
        let act_w = 128.0;
        let missed_label = velt_core::i18n::choose("应运行，已停止", "Expected to run · stopped");
        let status_w = if compact {
            0.0
        } else {
            self.painter
                .measure_text_width(missed_label, FontStyle::Small)
                .ceil()
                + 6.0
        };
        let start_w = if compact { 0.0 } else { 116.0 };
        let gap = 12.0;
        let fixed_w = mark_w
            + act_w
            + if compact {
                gap * 2.0
            } else {
                status_w + start_w + gap * 4.0
            };
        let flex_w = (content_w - fixed_w).max(120.0);
        let (name_w, desc_w) = if wide {
            let nw = (flex_w * 0.46).max(180.0);
            let dw = (flex_w - nw - gap).max(120.0);
            (nw, dw)
        } else {
            (flex_w, 0.0)
        };

        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(self.list_scroll.viewport);

        if matching_indices.is_empty() {
            let empty_msg = if filter == 3 && state.search_query.trim().is_empty() {
                if is_en {
                    "Every service that should run is running."
                } else {
                    "该启动的服务都已启动。"
                }
            } else if is_en {
                "No matching services."
            } else {
                "没有匹配的服务。"
            };
            self.painter.draw_text(
                empty_msg,
                Rect::new(content_x, list_top + 64.0, content_w, 28.0),
                FontStyle::Body,
                TextAlign::Center,
                &t.text_2,
            );
        } else {
            let first = ((scroll_y - top_pad) / row_h).floor().max(0.0) as usize;
            let visible_count = (list_h / row_h).ceil() as usize + 2;
            let fill_2 = fade_color(t.ink, if is_dark { 0.09 } else { 0.065 });
            let fill_2_hov = fade_color(t.ink, if is_dark { 0.15 } else { 0.115 });
            let ring_col = fade_color(t.ink, 0.30);
            let now = self.animation_time();

            for (disp_i, &svc_idx) in matching_indices
                .iter()
                .enumerate()
                .skip(first)
                .take(visible_count)
            {
                let s = &self.services[svc_idx];
                let y = list_top + top_pad + disp_i as f32 * row_h - scroll_y;
                if y + row_h < list_top || y > list_top + list_h {
                    continue;
                }
                let rr = Rect::new(content_x - 10.0, y, content_w + 20.0, row_h);
                let is_ctx = self.is_context_service(&s.name);
                let hovered = allow_hover && rr.contains(self.hover_pos.0, self.hover_pos.1);
                if hovered || is_ctx {
                    self.painter.fill_rounded_rect(rr, 8.0, &t.hover);
                }

                let status = if self.service_start_pending(&s.name) {
                    ServiceStatus::StartPending
                } else {
                    s.status
                };
                let is_running = status == ServiceStatus::Running;
                let is_stopped = status == ServiceStatus::Stopped;
                let warn = is_stopped && service_is_missed(s);
                let is_busy = matches!(
                    status,
                    ServiceStatus::StartPending | ServiceStatus::StopPending
                );

                // 1) StateMark (`24px` centered)
                let mut vx = content_x;
                let mark_cx = (vx + mark_w * 0.5).round();
                let mark_cy = (y + row_h * 0.5).round();
                if is_busy {
                    if mark_cy + 6.0 > list_top && mark_cy - 6.0 < list_top + list_h {
                        self.draw_service_progress(mark_cx, mark_cy, now);
                    }
                } else if warn {
                    self.painter.draw_ui_glyph(
                        UiGlyph::Warning,
                        Rect::new(mark_cx - 7.0, mark_cy - 7.0, 14.0, 14.0),
                        t.amber,
                    );
                } else if is_running {
                    let progress = self.service_running_mark(&s.name, now);
                    self.painter.fill_rounded_rect(
                        Rect::new(mark_cx - 4.0, mark_cy - 4.0, 8.0, 8.0),
                        4.0,
                        &fade_color(t.ink, 0.30 + 0.70 * progress),
                    );
                } else {
                    self.painter.stroke_rounded_rect(
                        Rect::new(mark_cx - 4.0, mark_cy - 4.0, 8.0, 8.0),
                        4.0,
                        1.5,
                        &ring_col,
                    );
                }
                vx += mark_w + gap;

                // 2) Display Name + Service ID / PID
                let title = if !s.display_name.is_empty() {
                    &s.display_name
                } else {
                    &s.name
                };
                let title_col = if is_stopped && !warn {
                    t.text_2
                } else {
                    t.text_1
                };
                self.painter.draw_text(
                    title,
                    Rect::new(vx, y + 10.0, name_w, 20.0),
                    FontStyle::BodyMedium,
                    TextAlign::Left,
                    &title_col,
                );
                label_buf.clear();
                if let Some(pid) = s.pid {
                    let _ = write!(label_buf, "{}  ·  PID {pid}", s.name);
                } else {
                    label_buf.push_str(&s.name);
                }
                if compact {
                    let status_label = match status {
                        ServiceStatus::Running => svs.status_running,
                        ServiceStatus::Stopped if warn => missed_label,
                        ServiceStatus::Stopped => svs.status_stopped,
                        ServiceStatus::Paused => svs.status_paused,
                        ServiceStatus::StartPending => svs.status_start_pending,
                        ServiceStatus::StopPending => svs.status_stop_pending,
                        ServiceStatus::Other(_) => svs.status_other,
                    };
                    label_buf.clear();
                    let _ = write!(label_buf, "{status_label}  ·  {}", s.name);
                }
                self.painter.draw_text(
                    &label_buf,
                    Rect::new(vx, y + 31.0, name_w, 16.0),
                    if compact {
                        FontStyle::Small
                    } else {
                        FontStyle::SmallMono
                    },
                    TextAlign::Left,
                    &if compact && warn { t.amber } else { t.text_3 },
                );
                vx += name_w + gap;

                // 3) Description (`wide` only)
                if wide {
                    let desc = if !s.description.is_empty() {
                        s.description.as_str()
                    } else if !s.display_name.is_empty() {
                        s.display_name.as_str()
                    } else {
                        "—"
                    };
                    self.painter.draw_text(
                        desc,
                        Rect::new(vx, y, (desc_w - 8.0).max(20.0), row_h),
                        FontStyle::Small,
                        TextAlign::Left,
                        &t.text_2,
                    );
                    vx += desc_w + gap;
                }

                // 4) Startup Type & Status (`!compact`)
                if !compact {
                    let type_txt = match s.start_type {
                        ServiceStartType::Auto => svs.start_auto,
                        ServiceStartType::AutoDelayed => svs.start_auto_delayed,
                        ServiceStartType::Manual => svs.start_manual,
                        ServiceStartType::Disabled => svs.start_disabled,
                        ServiceStartType::Boot => svs.start_boot,
                        ServiceStartType::System => svs.start_system,
                        ServiceStartType::Unknown => svs.start_unknown,
                    };
                    self.painter.draw_text(
                        type_txt,
                        Rect::new(vx, y, start_w, row_h),
                        FontStyle::Small,
                        TextAlign::Left,
                        &t.text_2,
                    );
                    vx += start_w + gap;

                    let (st_txt, st_col, st_style) = match status {
                        ServiceStatus::Running => (svs.status_running, t.text_1, FontStyle::Small),
                        ServiceStatus::Stopped if warn => (missed_label, t.amber, FontStyle::Small),
                        ServiceStatus::Stopped => (svs.status_stopped, t.text_3, FontStyle::Small),
                        ServiceStatus::Paused => (svs.status_paused, t.text_2, FontStyle::Small),
                        ServiceStatus::StartPending => {
                            (svs.status_start_pending, t.text_2, FontStyle::Small)
                        }
                        ServiceStatus::StopPending => {
                            (svs.status_stop_pending, t.text_2, FontStyle::Small)
                        }
                        ServiceStatus::Other(_) => (svs.status_other, t.text_3, FontStyle::Small),
                    };
                    self.painter.draw_text(
                        st_txt,
                        Rect::new(vx, y, status_w, row_h),
                        st_style,
                        TextAlign::Left,
                        &st_col,
                    );
                }

                // 5) Hover-revealed Actions (always visible on warn / compact / hovered / ctx)
                let name_key = self
                    .service_name_keys
                    .get(svc_idx)
                    .cloned()
                    .unwrap_or_else(|| Arc::from(s.name.as_str()));
                if !is_busy && (hovered || warn || compact || is_ctx) {
                    let act_right = content_x + content_w;
                    let btn_h = 28.0;
                    let btn_y = (y + (row_h - btn_h) * 0.5).round();
                    if is_running {
                        let stop_w = if is_en { 56.0 } else { 52.0 };
                        let stop_r = Rect::new(act_right - stop_w, btn_y, stop_w, btn_h);
                        let stop_hov =
                            allow_hover && stop_r.contains(self.hover_pos.0, self.hover_pos.1);
                        self.painter.fill_rounded_rect(
                            stop_r,
                            7.0,
                            if stop_hov { &fill_2_hov } else { &fill_2 },
                        );
                        self.painter.draw_text(
                            svs.btn_stop,
                            stop_r,
                            FontStyle::Small,
                            TextAlign::Center,
                            &t.text_1,
                        );
                        widgets::push_hit(
                            &mut self.hit_regions,
                            stop_r,
                            UiAction::ToggleService(Arc::clone(&name_key)),
                        );

                        let rst_r = Rect::new(stop_r.x - 6.0 - 28.0, btn_y, 28.0, btn_h);
                        let rst_hov =
                            allow_hover && rst_r.contains(self.hover_pos.0, self.hover_pos.1);
                        self.painter.fill_rounded_rect(
                            rst_r,
                            7.0,
                            if rst_hov { &fill_2_hov } else { &fill_2 },
                        );
                        self.painter.draw_ui_glyph(
                            UiGlyph::Restart,
                            Rect::new(rst_r.x + 7.0, rst_r.y + 7.0, 14.0, 14.0),
                            t.text_1,
                        );
                        widgets::push_hit(
                            &mut self.hit_regions,
                            rst_r,
                            UiAction::RestartService(Arc::clone(&name_key)),
                        );
                    } else {
                        let start_w_btn = if is_en { 72.0 } else { 66.0 };
                        let start_r = Rect::new(act_right - start_w_btn, btn_y, start_w_btn, btn_h);
                        let start_hov =
                            allow_hover && start_r.contains(self.hover_pos.0, self.hover_pos.1);
                        self.painter.fill_rounded_rect(
                            start_r,
                            7.0,
                            if start_hov { &fill_2_hov } else { &fill_2 },
                        );
                        self.painter.draw_ui_glyph(
                            UiGlyph::Play,
                            Rect::new(start_r.x + 10.0, start_r.y + 8.0, 12.0, 12.0),
                            t.text_1,
                        );
                        self.painter.draw_text(
                            svs.btn_start,
                            Rect::new(start_r.x + 24.0, start_r.y, start_r.w - 28.0, start_r.h),
                            FontStyle::Small,
                            TextAlign::Center,
                            &t.text_1,
                        );
                        widgets::push_hit(
                            &mut self.hit_regions,
                            start_r,
                            if is_stopped {
                                UiAction::StartService(Arc::clone(&name_key))
                            } else {
                                UiAction::ToggleService(Arc::clone(&name_key))
                            },
                        );
                    }
                }

                // Right-click context menu region
                let title_start = self.context_titles.len();
                let _ = write!(self.context_titles, "{}", s.name);
                self.rclick_regions.push(RClickRegion {
                    rect: rr,
                    title: title_start..self.context_titles.len(),
                    target: ContextTarget::Service {
                        name: name_key,
                        running: is_running,
                    },
                });
            }
        }
        drop(_clip);

        self.clip_regions_since(
            hit_start,
            dbl_start,
            rclick_start,
            self.list_scroll.viewport,
        );
        self.draw_scrollbar();

        self.cached_svc_indices = matching_indices;
        self.label_buf = label_buf;
    }
}
