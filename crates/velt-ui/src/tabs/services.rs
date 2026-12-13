//! Windows services tab.

use std::fmt::Write;
use std::sync::Arc;

use crate::components::table;
use crate::painter::{FontStyle, Rect, TextAlign, UiGlyph};
use crate::*;
use velt_core::{ServiceStartType, ServiceStatus};
use velt_state::AppState;

impl VeltUi {
    #[inline(never)]
    pub(crate) fn draw_services_tab(&mut self, r: Rect, state: &AppState) {
        let mut label_buf = std::mem::take(&mut self.label_buf);
        let t = self.theme;
        if !self.svc_cache_key.as_ref().is_some_and(|k| {
            (k.0, k.1.as_str()) == (self.services.len(), state.search_query.as_str())
        }) {
            let skey = (self.services.len(), state.search_query.clone());
            let q = state.search_query.to_ascii_lowercase();
            self.cached_svc_indices = self
                .services
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    q.is_empty()
                        || s.name.to_ascii_lowercase().contains(&q)
                        || s.display_name.to_ascii_lowercase().contains(&q)
                        || s.description.to_ascii_lowercase().contains(&q)
                        || s.pid.is_some_and(|p| p.to_string().contains(&q))
                })
                .map(|(i, _)| i)
                .collect();
            self.cached_svc_running = self
                .cached_svc_indices
                .iter()
                .filter(|&&i| self.services[i].status == ServiceStatus::Running)
                .count();
            self.svc_cache_key = Some(skey);
        }
        let matching_indices = std::mem::take(&mut self.cached_svc_indices);

        let running = self.cached_svc_running;
        let svs = &velt_core::i18n::strings().ui_services;
        let is_en = velt_core::i18n::current_lang() == velt_core::i18n::ResolvedLang::EnUs;
        let body = self.draw_page_header(r, svs.title, svs.subtitle, "");
        let summary_txt = format_text(
            &mut label_buf,
            format_args!(
                "{running} / {} {}",
                matching_indices.len(),
                svs.running_suffix
            ),
        );
        let csv_w = if is_en { 96.0 } else { 88.0 };
        self.draw_page_header_actions(
            r.x + r.w - 22.0,
            r.y + 13.0,
            28.0,
            Some((
                summary_txt,
                FontStyle::SmallMono,
                r.x + r.w - (csv_w + 22.0) - 132.0,
                r.y + 18.0,
                20.0,
            )),
            &[(svs.btn_export_csv, csv_w)],
            &mut |_| UiAction::ExportCsv(ActiveTab::Services),
        );

        let hdr = Rect::new(
            body.x + 20.0,
            body.y + 4.0,
            (body.w - 40.0).max(40.0),
            COLHDR_H - 4.0,
        );
        let act_w = 128.0;
        let [name_w, pid_w, desc_w, st_w, type_w] = crate::shell_layout::table_columns(
            hdr.w,
            [
                self.col_w(2, 0, 170.0),
                self.col_w(2, 1, 66.0),
                80.,
                84.,
                90.,
            ],
            [106., 48., 42., 58., 64.],
            2,
            act_w,
        );

        self.painter.draw_text(
            svs.col_name,
            Rect::new(hdr.x + 12.0, hdr.y, (name_w - 12.0).max(20.0), hdr.h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        let c0 = ColSide {
            col_idx: 0,
            default_w: 170.0,
            min_w: 120.0,
            max_w: 720.0,
        };
        let c1 = ColSide {
            col_idx: 1,
            default_w: 66.0,
            min_w: 56.0,
            max_w: 320.0,
        };
        let mut cx = hdr.x + name_w;
        self.push_col_divider(cx, hdr, 2, Some(c0), Some(c1));
        self.painter.draw_text(
            "PID",
            Rect::new(cx, hdr.y, (pid_w - 10.0).max(20.0), hdr.h),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_3,
        );
        cx += pid_w;
        self.push_col_divider(cx, hdr, 2, Some(c1), None);
        self.painter.draw_text(
            svs.col_description,
            Rect::new(cx + 12.0, hdr.y, (desc_w - 12.0).max(20.0), hdr.h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        cx += desc_w;
        self.draw_static_col_divider(cx, hdr);
        self.painter.draw_text(
            svs.col_status,
            Rect::new(cx, hdr.y, st_w, hdr.h),
            FontStyle::Small,
            TextAlign::Center,
            &t.text_3,
        );
        cx += st_w;
        self.draw_static_col_divider(cx, hdr);
        self.painter.draw_text(
            svs.col_start_type,
            Rect::new(cx, hdr.y, type_w, hdr.h),
            FontStyle::Small,
            TextAlign::Center,
            &t.text_3,
        );
        cx += type_w;
        self.draw_static_col_divider(cx, hdr);
        self.painter.draw_text(
            svs.col_actions,
            Rect::new(cx, hdr.y, act_w, hdr.h),
            FontStyle::Small,
            TextAlign::Center,
            &t.text_3,
        );

        let vis = self.begin_virtual_table(body, body.y + COLHDR_H, matching_indices.len());
        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(self.list_scroll.viewport);

        for (disp_i, &svc_idx) in matching_indices
            .iter()
            .enumerate()
            .skip(vis.first)
            .take(vis.count)
        {
            let s = &self.services[svc_idx];
            let Some(rr) = vis.row_rect(body, disp_i) else {
                continue;
            };
            let hovered = !self.any_overlay_open()
                && !self.col_menu_open
                && rr.contains(self.hover_pos.0, self.hover_pos.1);
            table::draw_row_shell(
                &self.painter,
                &t,
                rr,
                self.is_context_service(&s.name),
                hovered,
            );

            let mut vx = rr.x + 10.0;
            self.painter.draw_text(
                &s.name,
                Rect::new(vx + 12.0, rr.y, (name_w - 18.0).max(20.0), rr.h),
                FontStyle::Mono,
                TextAlign::Left,
                &t.text_1,
            );
            vx += name_w;
            let pid_str = if let Some(pid) = s.pid {
                format_text(&mut label_buf, format_args!("{pid}"))
            } else {
                "—"
            };
            self.painter.draw_text(
                pid_str,
                Rect::new(vx, rr.y, (pid_w - 10.0).max(20.0), rr.h),
                FontStyle::Mono,
                TextAlign::Right,
                &t.text_3,
            );
            vx += pid_w;
            let desc = if !s.display_name.is_empty() {
                &s.display_name
            } else {
                &s.description
            };
            self.painter.draw_text(
                desc,
                Rect::new(vx + 12.0, rr.y, desc_w - 20.0, rr.h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
            vx += desc_w;

            let (st_txt, st_col) = match s.status {
                ServiceStatus::Running => (svs.status_running, t.success),
                ServiceStatus::Stopped => (svs.status_stopped, t.text_3),
                ServiceStatus::Paused => (svs.status_paused, t.amber),
                ServiceStatus::StartPending => (svs.status_start_pending, t.amber),
                ServiceStatus::StopPending => (svs.status_stop_pending, t.amber),
                ServiceStatus::Other(_) => (svs.status_other, t.text_3),
            };
            self.painter.draw_text(
                st_txt,
                Rect::new(vx, rr.y, st_w, rr.h),
                FontStyle::Small,
                TextAlign::Center,
                &st_col,
            );
            vx += st_w;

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
                Rect::new(vx, rr.y, type_w, rr.h),
                FontStyle::Small,
                TextAlign::Center,
                &t.text_3,
            );
            vx += type_w;

            let is_running = s.status == ServiceStatus::Running;
            let name_key = self
                .service_name_keys
                .get(svc_idx)
                .cloned()
                .unwrap_or_else(|| Arc::from(s.name.as_str()));
            let btn_w = 54.0;
            let btn_h = 22.0;
            let btn_y = (rr.y + (rr.h - btn_h) * 0.5).round();
            let gap = 6.0;
            let start_x = (vx + (act_w - (btn_w * 2.0 + gap)) * 0.5).round();
            let allow_hover = !self.any_overlay_open() && !self.col_menu_open;
            for (i, (glyph, label, action)) in [
                (
                    if is_running {
                        UiGlyph::Stop
                    } else {
                        UiGlyph::Play
                    },
                    if is_running {
                        svs.btn_stop
                    } else {
                        svs.btn_start
                    },
                    UiAction::ToggleService(Arc::clone(&name_key)),
                ),
                (
                    UiGlyph::Restart,
                    svs.btn_restart,
                    UiAction::RestartService(Arc::clone(&name_key)),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let br = Rect::new(start_x + i as f32 * (btn_w + gap), btn_y, btn_w, btn_h);
                let bhov = allow_hover && br.contains(self.hover_pos.0, self.hover_pos.1);
                if bhov {
                    self.painter.fill_rounded_rect(br, 5.0, &t.hover);
                }
                let fg = if bhov { t.text_1 } else { t.text_2 };
                self.painter.draw_ui_glyph(
                    glyph,
                    Rect::new(br.x + 5.0, br.y + 5.0, 12.0, 12.0),
                    fg,
                );
                self.painter.draw_text(
                    label,
                    Rect::new(br.x + 19.0, br.y, br.w - 21.0, br.h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &fg,
                );
                widgets::push_hit(&mut self.hit_regions, br, action);
            }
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
        drop(_clip);
        self.clip_regions_since(
            hit_start,
            dbl_start,
            rclick_start,
            self.list_scroll.viewport,
        );
        self.cached_svc_indices = matching_indices;
        self.label_buf = label_buf;
    }
}
