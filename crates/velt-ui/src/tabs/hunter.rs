//! File lock & listening port hunter tab (`Ports.tsx` + `Headline.tsx` 1:1 native rewrite).

use std::fmt::Write;
use std::sync::Arc;

use crate::components::table::{self, InlineAction};
use crate::components::widgets;
use crate::painter::{FontStyle, Rect, TextAlign, UiGlyph};
use crate::theme::ThemeMode;
use crate::*;
use velt_core::PortProtocol;
use velt_state::{
    AppState, PortDisplayItem, PortProtoFilter, PortStateFilter, is_wildcard_port_address,
};

pub(crate) fn empty_ports_message(
    status: velt_core::SampleStatus,
    unfiltered: bool,
) -> &'static str {
    let hs = &velt_core::i18n::strings().ui_hunter;
    match status {
        velt_core::SampleStatus::Unavailable => hs.ports_unavailable,
        velt_core::SampleStatus::NotRequested => hs.ports_waiting,
        velt_core::SampleStatus::Ready if unfiltered => hs.ports_empty_all,
        velt_core::SampleStatus::Ready => hs.ports_empty_filtered,
    }
}

#[test]
fn telemetry_review_port_failure_is_not_an_empty_machine() {
    use velt_core::SampleStatus::*;
    let hs = &velt_core::i18n::strings().ui_hunter;
    assert_eq!(empty_ports_message(Ready, true), hs.ports_empty_all);
    assert_eq!(empty_ports_message(Ready, false), hs.ports_empty_filtered);
    for unfiltered in [true, false] {
        assert_eq!(
            empty_ports_message(Unavailable, unfiltered),
            hs.ports_unavailable
        );
        assert_eq!(
            empty_ports_message(NotRequested, unfiltered),
            hs.ports_waiting
        );
    }
}

impl VeltUi {
    pub fn hunter_filtered_ports<'a>(&self, state: &'a AppState) -> Vec<&'a ListeningPort> {
        let Some(snap) = &state.latest else {
            return Vec::new();
        };
        self.hunter_filtered_port_indices(state)
            .into_iter()
            .map(|i| &snap.ports[i])
            .collect()
    }

    pub(crate) fn hunter_filtered_port_indices(&self, state: &AppState) -> Vec<usize> {
        let mut indices = Vec::new();
        self.collect_filtered_port_indices(state, &mut indices);
        indices
    }

    pub(crate) fn collect_filtered_port_indices(&self, state: &AppState, out: &mut Vec<usize>) {
        let Some(snap) = &state.latest else {
            out.clear();
            return;
        };
        velt_state::filter_port_indices_into(
            &snap.ports,
            &self.hunter_port_input,
            self.port_state_filter,
            |port| {
                #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
                if self.uses_left_nav() {
                    let wildcard = is_wildcard_port_address(&port.local_addr);
                    let binding = match self.fluent.ports_scope {
                        1 => wildcard,
                        2 => !wildcard,
                        _ => true,
                    };
                    let protocol = match self.fluent.ports_proto {
                        1 => port.protocol == PortProtocol::Tcp,
                        2 => port.protocol == PortProtocol::Udp,
                        _ => true,
                    };
                    return binding && protocol;
                }
                self.port_proto_filter.matches(port)
            },
            out,
        );
    }

    pub(crate) fn ensure_port_display_cache(&mut self, state: &AppState) {
        if !self.hunter_port_input.trim().is_empty() && self.port_expand_anim.take().is_some() {
            self.port_display_cache_key = None;
        }
        if self.port_display_cache_key.as_ref().is_some_and(|k| {
            (k.0, k.1.as_str(), k.2, k.3, k.4)
                == (
                    state.view_rev,
                    self.hunter_port_input.as_str(),
                    self.port_proto_filter,
                    self.port_state_filter,
                    self.port_group_by_app,
                )
        }) {
            return;
        }
        let pkey = (
            state.view_rev,
            self.hunter_port_input.clone(),
            self.port_proto_filter,
            self.port_state_filter,
            self.port_group_by_app,
        );
        let mut retained = None;
        let (items, matched_count) = if let Some(snap) = &state.latest {
            if let Some(anim) = self.port_expand_anim.as_ref().filter(|a| !a.open) {
                let mut groups = self.expanded_port_groups.clone();
                groups.insert(anim.key.to_string());
                retained = Some(groups);
            }
            velt_state::build_port_display_items(
                &snap.ports,
                &self.hunter_port_input,
                self.port_proto_filter,
                self.port_state_filter,
                self.port_group_by_app,
                retained.as_ref().unwrap_or(&self.expanded_port_groups),
            )
        } else {
            (Vec::new(), 0)
        };
        self.port_group_keys.clear();
        self.cached_port_keys.clear();
        self.cached_port_keys.reserve(items.len());
        for item in &items {
            match item {
                PortDisplayItem::GroupHeader { process_name, .. } => {
                    self.port_group_keys.push(Arc::from(
                        velt_core::to_lowercase_unicode(process_name).as_str(),
                    ));
                    self.cached_port_keys.push(None);
                }
                PortDisplayItem::Port(index) => {
                    let key = state
                        .latest
                        .as_ref()
                        .and_then(|s| s.ports.get(*index))
                        .map(|port| Arc::new(PortKey::from_port(port)));
                    self.cached_port_keys.push(key);
                }
            }
        }
        self.cached_port_items = items;
        self.cached_port_matched_count = matched_count;
        self.port_display_cache_key = Some(pkey);
    }

    pub(crate) fn draw_hunter_tab(&mut self, r: Rect, state: &AppState) {
        let mut label_buf = std::mem::take(&mut self.label_buf);
        let t = self.theme;
        let is_dark = t.mode == ThemeMode::Dark;
        if self.hunter_mode == HunterMode::Port {
            self.ensure_port_display_cache(state);
        }
        let filtered_ports = if self.hunter_mode == HunterMode::Port {
            if !self.port_cache_key.as_ref().is_some_and(|k| {
                (k.0, k.1.as_str(), k.2, k.3)
                    == (
                        state.view_rev,
                        self.hunter_port_input.as_str(),
                        self.port_proto_filter,
                        self.port_state_filter,
                    )
            }) {
                let pkey = (
                    state.view_rev,
                    self.hunter_port_input.clone(),
                    self.port_proto_filter,
                    self.port_state_filter,
                );
                self.port_addr_cache.retain(|addr| {
                    state.latest.as_ref().is_some_and(|snap| {
                        snap.ports
                            .iter()
                            .any(|p| p.local_addr.as_str() == addr.as_ref())
                    })
                });
                self.cached_ports = self.hunter_filtered_port_indices(state);
                self.port_cache_key = Some(pkey);
            }
            std::mem::take(&mut self.cached_ports)
        } else {
            Vec::new()
        };

        let hs = &velt_core::i18n::strings().ui_hunter;
        let is_en = velt_core::i18n::is_en();
        let allow_hover = !self.any_overlay_open() && !self.col_menu_open;

        let (total_ports, wide_ports) = state.latest.as_ref().map_or((0, 0), |snap| {
            let mut wide = 0usize;
            for p in &snap.ports {
                if is_wildcard_port_address(&p.local_addr) {
                    wide += 1;
                }
            }
            (snap.ports.len(), wide)
        });

        // ── 1. Sky Headline (`Headline.tsx` `PortsLine`) ──
        let body = self.draw_page_header(r, "", "", "");
        let status = state
            .latest
            .as_ref()
            .map_or(velt_core::SampleStatus::NotRequested, |s| {
                s.summary.port_status
            });
        if self.hunter_mode == HunterMode::File || status != velt_core::SampleStatus::Ready {
            let caption = if self.hunter_mode == HunterMode::Port {
                empty_ports_message(status, true)
            } else if self.hunter_error.is_some() {
                velt_core::i18n::choose("文件占用查询失败", "File lock query failed")
            } else if self.hunter_query_pending {
                velt_core::i18n::choose("正在检查文件占用…", "Checking file locks…")
            } else if self.hunter_queried_path.is_some() {
                let count = self.hunter_lockers.len();
                if is_en {
                    format_text(&mut label_buf, format_args!("Locking processes: {count}"))
                } else {
                    format_text(&mut label_buf, format_args!("占用此路径的进程：{count}"))
                }
            } else {
                velt_core::i18n::choose("查找文件占用", "Find file locks")
            };
            self.painter.draw_text(
                caption,
                Rect::new(r.x + 28.0, r.y + 12.0, r.w - 56.0, 32.0),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
        } else {
            let hx = r.x + 28.0;
            let hy = r.y + 12.0;
            let hh = 32.0;
            label_buf.clear();
            let _ = write!(label_buf, "{total_ports}");
            let n1_w = self.draw_rolling_text(
                6,
                &label_buf,
                Rect::new(hx, hy, 96.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            let s1 = if is_en { " ports" } else { " 个端口" };
            let s1_w = self.painter.measure_text_width(s1, FontStyle::Headline);
            self.painter.draw_text(
                s1,
                Rect::new(hx + n1_w, hy, s1_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            let mid = if is_en { ", " } else { "，" };
            let mid_w = self.painter.measure_text_width(mid, FontStyle::Headline);
            let mut cur_x = hx + n1_w + s1_w;
            self.painter.draw_text(
                mid,
                Rect::new(cur_x, hy, mid_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_2,
            );
            cur_x += mid_w;

            label_buf.clear();
            let _ = write!(label_buf, "{wide_ports}");
            let n2_w = self.draw_rolling_text(
                7,
                &label_buf,
                Rect::new(cur_x, hy, 80.0, hh),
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
            let tail = if is_en {
                " on all interfaces"
            } else {
                "绑定所有接口"
            };
            self.painter.draw_text(
                tail,
                Rect::new(cur_x, hy, (r.x + r.w - 36.0 - cur_x).max(60.0), hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_2,
            );
        }

        // ── 2. Top Mode Tabs (`Ports.tsx` `<Tabs>`: Listening ports | File locks) ──
        let pad_x = 26.0;
        let px = body.x + pad_x;
        let pw = (body.w - pad_x * 2.0).max(200.0);
        let tab_bar_y = body.y;
        let tab_bar_h = 38.0;

        let mode_tabs: [(HunterMode, &str); 2] = if is_en {
            [
                (HunterMode::Port, "Listening ports"),
                (HunterMode::File, "File locks"),
            ]
        } else {
            [
                (HunterMode::Port, "监听端口"),
                (HunterMode::File, "文件占用"),
            ]
        };
        let mut tx = px - 8.0;
        let mut active_ul_x = px;
        let mut active_ul_w = 60.0;
        for (mode, lbl) in mode_tabs {
            let active = self.hunter_mode == mode;
            let style = if active {
                FontStyle::BodyMedium
            } else {
                FontStyle::Body
            };
            let lw = self.painter.measure_text_width(lbl, style);
            let tr = Rect::new(tx, tab_bar_y + 3.0, (lw + 18.0).ceil(), 32.0);
            let hov = allow_hover && tr.contains(self.hover_pos.0, self.hover_pos.1);
            let fg = if active || hov { t.text_1 } else { t.text_2 };
            self.painter.draw_text(
                lbl,
                Rect::new(tr.x + 9.0, tr.y, lw + 4.0, tr.h),
                style,
                TextAlign::Left,
                &fg,
            );
            widgets::push_hit(&mut self.hit_regions, tr, UiAction::SetHunterMode(mode));
            if active {
                active_ul_x = tr.x + 9.0;
                active_ul_w = lw;
            }
            tx += tr.w + 6.0;
        }
        let tab_line_y = (tab_bar_y + tab_bar_h - 0.5).floor() + 0.5;
        self.painter
            .draw_line(px, tab_line_y, px + pw, tab_line_y, 1.0, &t.border);
        self.painter.fill_rounded_rect(
            Rect::new(
                active_ul_x.round(),
                tab_bar_y + tab_bar_h - 2.0,
                active_ul_w.round().max(24.0),
                2.0,
            ),
            1.0,
            &t.ink,
        );

        let content_top = tab_bar_y + tab_bar_h;
        let fill_2 = fade_color(t.ink, if is_dark { 0.09 } else { 0.065 });
        let fill_2_hov = fade_color(t.ink, if is_dark { 0.15 } else { 0.115 });

        match self.hunter_mode {
            HunterMode::File => {
                // ── 3A. File Locks Drop Zone (`Ports.tsx` `LocksView`) ──
                let drop_card_y = content_top + 14.0;
                let drop_card_h = 166.0;
                let drop_w = pw.min(760.0);
                let drop_x = (px + (pw - drop_w) * 0.5).round();
                let drop_r = Rect::new(drop_x, drop_card_y, drop_w, drop_card_h);
                let drop_bg = fade_color(t.ink, if is_dark { 0.048 } else { 0.032 });
                let drop_border = fade_color(t.ink, if is_dark { 0.22 } else { 0.18 });
                self.painter.fill_rounded_rect(drop_r, 14.0, &drop_bg);
                self.painter
                    .stroke_rounded_rect(drop_r, 14.0, 1.25, &drop_border);

                // Centered Folder badge
                let icon_box = Rect::new(
                    (drop_r.x + (drop_r.w - 38.0) * 0.5).round(),
                    drop_r.y + 16.0,
                    38.0,
                    38.0,
                );
                self.painter.fill_rounded_rect(icon_box, 10.0, &t.panel);
                self.painter
                    .stroke_rounded_rect(icon_box, 10.0, 1.0, &t.border);
                self.painter.draw_ui_glyph(
                    UiGlyph::Folder,
                    Rect::new(icon_box.x + 11.0, icon_box.y + 11.0, 16.0, 16.0),
                    t.text_1,
                );

                let drop_title = if is_en {
                    "Drop a file or folder here"
                } else {
                    "把文件或文件夹拖进来"
                };
                self.painter.draw_text(
                    drop_title,
                    Rect::new(drop_r.x + 16.0, drop_r.y + 60.0, drop_r.w - 32.0, 22.0),
                    FontStyle::BodyMedium,
                    TextAlign::Center,
                    &t.text_1,
                );
                let drop_sub = self.hunter_selected_summary.as_deref().unwrap_or(if is_en {
                    "Find what's holding it, then decide what to end"
                } else {
                    "找出谁占着它，再决定要不要结束"
                });
                self.painter.draw_text(
                    drop_sub,
                    Rect::new(drop_r.x + 16.0, drop_r.y + 82.0, drop_r.w - 32.0, 18.0),
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_2,
                );

                // Path input + File / Folder pickers + Solid Ink Check button
                let form_y = (drop_r.y + 112.0).round();
                let form_pad = 24.0;
                let form_w = (drop_r.w - form_pad * 2.0).max(200.0);
                let form_x = drop_r.x + form_pad;
                let btn_check_w = if is_en { 74.0 } else { 68.0 };
                let btn_folder_w = if is_en { 82.0 } else { 76.0 };
                let btn_file_w = if is_en { 70.0 } else { 68.0 };
                let check_r = Rect::new(form_x + form_w - btn_check_w, form_y, btn_check_w, 34.0);
                let folder_r =
                    Rect::new(check_r.x - 6.0 - btn_folder_w, form_y, btn_folder_w, 34.0);
                let file_r = Rect::new(folder_r.x - 6.0 - btn_file_w, form_y, btn_file_w, 34.0);
                let inp_w = (file_r.x - 8.0 - form_x).max(80.0);
                let inp_r = Rect::new(form_x, form_y, inp_w, 34.0);

                let has_inp = !self.hunter_file_input.is_empty();
                let focused = self.is_input_focused(FocusedInput::HunterFile);
                let file_txt = std::mem::take(&mut self.hunter_file_input);
                self.draw_text_input(TextInputSpec {
                    rect: inp_r,
                    input: InputSlot::HunterFile,
                    text: &file_txt,
                    placeholder: hs.file_placeholder,
                    font: FontStyle::SmallMono,
                    radius: 8.0,
                    bg: t.panel,
                    border: if focused { t.ink } else { t.border },
                    pad_left: 10.0,
                    pad_right: 10.0,
                    focused,
                    alpha: 1.0,
                    focus_action: Some(UiAction::FocusHunterInput),
                    clear_action: has_inp.then_some((
                        UiAction::ClearHunterFile,
                        widgets::CloseBtnStyle::Pill,
                        false,
                    )),
                });
                self.hunter_file_input = file_txt;

                for (br, lbl, act) in [
                    (file_r, hs.btn_pick_file, UiAction::PickHunterFiles),
                    (folder_r, hs.btn_pick_folder, UiAction::PickHunterFolder),
                ] {
                    let bhov = allow_hover && br.contains(self.hover_pos.0, self.hover_pos.1);
                    self.painter.fill_rounded_rect(
                        br,
                        8.0,
                        if bhov { &fill_2_hov } else { &t.panel },
                    );
                    self.painter.stroke_rounded_rect(br, 8.0, 1.0, &t.border);
                    self.painter
                        .draw_text(lbl, br, FontStyle::Small, TextAlign::Center, &t.text_1);
                    widgets::push_hit(&mut self.hit_regions, br, act);
                }

                // Solid ink Check button
                let chov = allow_hover && check_r.contains(self.hover_pos.0, self.hover_pos.1);
                let check_bg = if chov { fade_color(t.ink, 0.86) } else { t.ink };
                self.painter.fill_rounded_rect(check_r, 8.0, &check_bg);
                self.painter.draw_text(
                    if is_en { "Check" } else { "检查" },
                    check_r,
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.ink_inv,
                );
                widgets::push_hit(&mut self.hit_regions, check_r, UiAction::RunHunterFileCheck);

                // Results area below drop card
                let list_y = drop_r.y + drop_r.h + 18.0;
                let list_h = (body.y + body.h - list_y).max(1.0);
                self.list_scroll.viewport = Rect::new(body.x, list_y, body.w, list_h);

                if let Some(err) = &self.hunter_error {
                    self.painter.draw_text(
                        format_text(
                            &mut label_buf,
                            format_args!("{}{err}", hs.query_failed_prefix),
                        ),
                        Rect::new(drop_x, list_y + 16.0, drop_w, 28.0),
                        FontStyle::Body,
                        TextAlign::Center,
                        &t.danger,
                    );
                    self.label_buf = label_buf;
                    return;
                }
                if self.hunter_query_pending {
                    self.painter.draw_text(
                        if is_en {
                            "Checking for locks…"
                        } else {
                            "正在检查占用…"
                        },
                        Rect::new(drop_x, list_y + 16.0, drop_w, 28.0),
                        FontStyle::Body,
                        TextAlign::Center,
                        &t.text_2,
                    );
                    self.label_buf = label_buf;
                    return;
                }
                if self.hunter_queried_path.is_none() {
                    self.label_buf = label_buf;
                    return;
                }
                if self.hunter_lockers.is_empty() {
                    let ok_msg = if is_en {
                        "No locking processes found."
                    } else {
                        "未发现占用此路径的进程。"
                    };
                    self.painter.draw_text(
                        ok_msg,
                        Rect::new(drop_x, list_y + 18.0, drop_w, 26.0),
                        FontStyle::BodyMedium,
                        TextAlign::Center,
                        &t.text_1,
                    );
                    if let Some(qp) = self.hunter_queried_path.as_deref() {
                        self.painter.draw_text(
                            qp,
                            Rect::new(drop_x, list_y + 46.0, drop_w, 20.0),
                            FontStyle::SmallMono,
                            TextAlign::Center,
                            &t.text_3,
                        );
                    }
                    self.label_buf = label_buf;
                    return;
                }

                // Result summary + airy 56px locker rows
                let row_h = 54.0_f32;
                let header_h = 30.0_f32;
                let total_h = header_h + self.hunter_lockers.len() as f32 * row_h + 24.0;
                self.list_scroll.content_h = total_h;
                self.list_scroll.clamp(list_h, total_h);
                let scroll_y = self.list_scroll.offset;

                let hit_start = self.hit_regions.len();
                let dbl_start = self.dbl_regions.len();
                let rclick_start = self.rclick_regions.len();
                let _clip = self.painter.push_clip(self.list_scroll.viewport);
                let lockers = std::mem::take(&mut self.hunter_lockers);

                let sum_y = list_y - scroll_y;
                if sum_y + header_h >= list_y {
                    let sum_txt = format_text(
                        &mut label_buf,
                        format_args!("{} {}", lockers.len(), hs.lockers_suffix),
                    );
                    self.painter.draw_text(
                        sum_txt,
                        Rect::new(drop_x, sum_y, drop_w, 24.0),
                        FontStyle::BodyMedium,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    let sep_y = (sum_y + header_h - 0.5).floor() + 0.5;
                    self.painter
                        .draw_line(drop_x, sep_y, drop_x + drop_w, sep_y, 1.0, &t.border);
                }

                let act_w = 136.0;
                let pid_w = 72.0;
                let info_w = (drop_w - act_w - pid_w - 40.0).max(120.0);

                for (idx, row) in lockers.iter().enumerate() {
                    let y = list_y + header_h + idx as f32 * row_h - scroll_y;
                    if y + row_h < list_y || y > list_y + list_h {
                        continue;
                    }
                    let rr = Rect::new(drop_x - 8.0, y, drop_w + 16.0, row_h);
                    let hovered = allow_hover && rr.contains(self.hover_pos.0, self.hover_pos.1);
                    if hovered || self.is_context_pid(row.pid) {
                        self.painter.fill_rounded_rect(rr, 8.0, &t.hover);
                    }
                    let row_sep_y = (y + row_h - 0.5).floor() + 0.5;
                    self.painter.draw_line(
                        drop_x,
                        row_sep_y,
                        drop_x + drop_w,
                        row_sep_y,
                        1.0,
                        &t.border,
                    );

                    self.draw_process_icon(
                        &row.exe_path,
                        Rect::new(drop_x + 4.0, (y + (row_h - 20.0) * 0.5).round(), 20.0, 20.0),
                    );
                    self.painter.draw_text(
                        &row.process_name,
                        Rect::new(drop_x + 32.0, y + 9.0, info_w, 20.0),
                        FontStyle::BodyMedium,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    let sub_txt = if !row.matched_target.is_empty() {
                        row.matched_target.as_str()
                    } else if !row.exe_path.is_empty() {
                        row.exe_path.as_str()
                    } else {
                        row.app_type
                    };
                    self.painter.draw_text(
                        sub_txt,
                        Rect::new(drop_x + 32.0, y + 30.0, info_w, 16.0),
                        FontStyle::SmallMono,
                        TextAlign::Left,
                        &t.text_3,
                    );

                    let pid_x = drop_x + drop_w - act_w - pid_w;
                    self.painter.draw_text(
                        format_text(&mut label_buf, format_args!("PID {}", row.pid)),
                        Rect::new(pid_x, y, pid_w - 8.0, row_h),
                        FontStyle::SmallMono,
                        TextAlign::Right,
                        &t.text_3,
                    );

                    let actions = [
                        InlineAction {
                            label: hs.btn_view_details,
                            width: 56.0,
                            danger: false,
                            enabled: true,
                        },
                        InlineAction {
                            label: hs.btn_end_task,
                            width: if is_en { 64.0 } else { 58.0 },
                            danger: true,
                            enabled: row.pid > 4,
                        },
                    ];
                    let pid = row.pid;
                    let create_time = row.create_time;
                    table::draw_inline_actions(
                        &self.painter,
                        &t,
                        &mut self.hit_regions,
                        drop_x + drop_w - act_w,
                        act_w,
                        rr,
                        6.0,
                        &actions,
                        &mut |i| {
                            if i == 0 {
                                Some(UiAction::OpenProInspectorPid(pid))
                            } else {
                                (pid > 4).then_some(UiAction::EndProcessPid(pid, create_time))
                            }
                        },
                    );
                    self.dbl_regions.push(DoubleClickRegion {
                        rect: rr,
                        action: DoubleClickAction::OpenProInspector(row.pid),
                    });
                    let title_start = self.context_titles.len();
                    let _ = write!(
                        self.context_titles,
                        "{} · PID {}",
                        row.process_name, row.pid
                    );
                    self.rclick_regions.push(RClickRegion {
                        rect: rr,
                        title: title_start..self.context_titles.len(),
                        target: ContextTarget::Process {
                            pid: row.pid,
                            create_time: row.create_time,
                            has_children: false,
                            is_expanded: false,
                            is_suspended: row.is_suspended,
                            has_exe: !row.exe_path.is_empty(),
                            has_window: state
                                .latest
                                .as_ref()
                                .and_then(|s| {
                                    self.process_indices
                                        .get(&row.pid)
                                        .and_then(|&i| s.processes.get(i))
                                })
                                .is_some_and(|p| !p.window_title.is_empty()),
                            is_watched: state.process_watch.is_watching_instance(
                                &row.exe_path,
                                row.pid,
                                row.create_time,
                            ),
                            is_explorer: row.process_name.eq_ignore_ascii_case("explorer.exe"),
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
                self.draw_scrollbar();
                self.hunter_lockers = lockers;
            }
            HunterMode::Port => {
                // ── 3B. Prominent `:port` Search Row + Quick Dev Port Pills (`Ports.tsx`) ──
                let search_y = (content_top + 12.0).round();
                let search_h = 36.0;
                let quick_ports: [u16; 7] = [80, 443, 3000, 5173, 8080, 5432, 6379];
                let active_port_num = self
                    .hunter_port_input
                    .trim()
                    .trim_start_matches(':')
                    .parse::<u16>()
                    .ok();

                let quick_total_w = 7.0 * 58.0;
                let show_quick_inline = pw >= 760.0;
                let query_btn_w = if is_en { 66.0 } else { 58.0 };
                let inp_block_w = if show_quick_inline {
                    (pw - quick_total_w - 24.0).max(200.0)
                } else {
                    pw
                };

                let has_inp = !self.hunter_port_input.is_empty();
                let focused = self.is_input_focused(FocusedInput::HunterPort);
                let inp_r = Rect::new(
                    px,
                    search_y + 2.0,
                    (inp_block_w - query_btn_w - 8.0).max(90.0),
                    search_h - 4.0,
                );
                let port_txt = std::mem::take(&mut self.hunter_port_input);
                self.draw_text_input(TextInputSpec {
                    rect: inp_r,
                    input: InputSlot::HunterPort,
                    text: &port_txt,
                    placeholder: hs.port_placeholder,
                    font: FontStyle::BodyMedium,
                    radius: 0.0,
                    bg: D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    },
                    border: D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    },
                    pad_left: 4.0,
                    pad_right: 26.0,
                    focused,
                    alpha: 1.0,
                    focus_action: Some(UiAction::FocusHunterInput),
                    clear_action: has_inp.then_some((
                        UiAction::ClearHunterPort,
                        widgets::CloseBtnStyle::Pill,
                        false,
                    )),
                });
                self.hunter_port_input = port_txt;

                // Clean bottom hairline under `:port` input (`border-b-[1.5px] border-ink/18 focus:border-ink`)
                let ul_y = (search_y + search_h - 1.0).floor() + 0.5;
                let ul_col = if focused {
                    t.ink
                } else {
                    fade_color(t.ink, 0.18)
                };
                self.painter
                    .draw_line(px, ul_y, inp_r.x + inp_r.w, ul_y, 1.5, &ul_col);

                // Compact query button right of input
                let qbtn_r = Rect::new(inp_r.x + inp_r.w + 8.0, search_y + 4.0, query_btn_w, 28.0);
                let qhov = allow_hover && qbtn_r.contains(self.hover_pos.0, self.hover_pos.1);
                self.painter.fill_rounded_rect(
                    qbtn_r,
                    7.0,
                    if qhov { &fill_2_hov } else { &fill_2 },
                );
                self.painter.draw_text(
                    hs.btn_query_port,
                    qbtn_r,
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_1,
                );
                widgets::push_hit(&mut self.hit_regions, qbtn_r, UiAction::RunHunterPortQuery);

                // Quick common port pills with live in-use dot (`Ports.tsx`)
                let mut qx = if show_quick_inline {
                    (px + pw - quick_total_w + 4.0).round()
                } else {
                    px
                };
                let qy = if show_quick_inline {
                    search_y + 4.0
                } else {
                    search_y + search_h + 10.0
                };
                for port in quick_ports {
                    let pr = Rect::new(qx, qy, 54.0, 28.0);
                    if pr.x + pr.w > px + pw + 2.0 {
                        break;
                    }
                    let active = active_port_num == Some(port);
                    let used = state
                        .latest
                        .as_ref()
                        .is_some_and(|snap| snap.ports.iter().any(|p| p.local_port == port));
                    let hov = allow_hover && pr.contains(self.hover_pos.0, self.hover_pos.1);
                    if active {
                        self.painter.fill_rounded_rect(pr, 7.0, &t.ink);
                    } else if hov {
                        self.painter.fill_rounded_rect(pr, 7.0, &fill_2);
                    }
                    let fg = if active {
                        t.ink_inv
                    } else if hov {
                        t.text_1
                    } else {
                        t.text_2
                    };
                    let dot_r =
                        Rect::new(pr.x + 8.0, (pr.y + (pr.h - 5.0) * 0.5).round(), 5.0, 5.0);
                    if used {
                        self.painter.fill_rounded_rect(dot_r, 2.5, &fg);
                    } else {
                        self.painter
                            .stroke_rounded_rect(dot_r, 2.5, 1.0, &fade_color(fg, 0.5));
                    }
                    self.painter.draw_text(
                        format_text(&mut label_buf, format_args!("{port}")),
                        Rect::new(pr.x + 16.0, pr.y, pr.w - 18.0, pr.h),
                        FontStyle::SmallMono,
                        TextAlign::Left,
                        &fg,
                    );
                    widgets::push_hit(&mut self.hit_regions, pr, UiAction::SelectQuickPort(port));
                    qx += 58.0;
                }

                // ── 4. Filter & Action Bar (`Ports.tsx` Segmented + Group/DNS/Export) ──
                let filter_y = if show_quick_inline {
                    (search_y + search_h + 14.0).round()
                } else {
                    (qy + 38.0).round()
                };
                let bar_h = 28.0;

                // Right-aligned ghost action buttons: [ Group by app ] [ Flush DNS ] [ Export ]
                let csv_w = if is_en { 72.0 } else { 64.0 };
                let dns_w = if is_en { 82.0 } else { 78.0 };
                let grp_w = if is_en { 98.0 } else { 88.0 };
                let protocols = [
                    (PortProtoFilter::All, hs.filter_all_proto),
                    (PortProtoFilter::Tcp, "TCP"),
                    (PortProtoFilter::TcpV6, "TCPv6"),
                    (PortProtoFilter::Udp, "UDP"),
                    (PortProtoFilter::UdpV6, "UDPv6"),
                ];
                let states = [
                    (PortStateFilter::All, hs.filter_all_state),
                    (PortStateFilter::Listening, "LISTENING"),
                    (PortStateFilter::Bound, "BOUND"),
                ];
                let pill_width = |label| {
                    self.painter
                        .measure_text_width(label, FontStyle::Small)
                        .ceil()
                        + 16.0
                };
                let filter_width: f32 = protocols
                    .iter()
                    .map(|(_, label)| pill_width(label) + 4.0)
                    .sum::<f32>()
                    + states
                        .iter()
                        .map(|(_, label)| pill_width(label) + 4.0)
                        .sum::<f32>()
                    + 4.0;
                let action_width = csv_w + dns_w + grp_w + 12.0;
                let actions_y = if filter_width + action_width + 12.0 > pw {
                    filter_y + bar_h + 6.0
                } else {
                    filter_y
                };
                let csv_r = Rect::new((px + pw - csv_w).round(), actions_y, csv_w, bar_h);
                let dns_r = Rect::new(csv_r.x - 6.0 - dns_w, actions_y, dns_w, bar_h);
                let grp_r = Rect::new(dns_r.x - 6.0 - grp_w, actions_y, grp_w, bar_h);

                // Group by app button (solid ink when active, ghost when off)
                let ghov = allow_hover && grp_r.contains(self.hover_pos.0, self.hover_pos.1);
                if self.port_group_by_app {
                    self.painter.fill_rounded_rect(grp_r, 7.0, &t.ink);
                } else if ghov {
                    self.painter.fill_rounded_rect(grp_r, 7.0, &fill_2);
                }
                self.painter.draw_text(
                    hs.btn_group_by_app,
                    grp_r,
                    FontStyle::Small,
                    TextAlign::Center,
                    if self.port_group_by_app {
                        &t.ink_inv
                    } else if ghov {
                        &t.text_1
                    } else {
                        &t.text_2
                    },
                );
                widgets::push_hit(&mut self.hit_regions, grp_r, UiAction::TogglePortGroupByApp);

                for (br, lbl, act) in [
                    (dns_r, hs.btn_flush_dns, UiAction::FlushDnsCache),
                    (
                        csv_r,
                        if is_en { "Export" } else { "导出" },
                        UiAction::ExportCsv(ActiveTab::Hunter),
                    ),
                ] {
                    let bhov = allow_hover && br.contains(self.hover_pos.0, self.hover_pos.1);
                    if bhov {
                        self.painter.fill_rounded_rect(br, 7.0, &fill_2);
                    }
                    self.painter.draw_text(
                        lbl,
                        br,
                        FontStyle::Small,
                        TextAlign::Center,
                        if bhov { &t.text_1 } else { &t.text_2 },
                    );
                    widgets::push_hit(&mut self.hit_regions, br, act);
                }

                // Left-aligned pure-ink protocol + state filter pills
                let mut fx = px;
                for (pf, lbl) in protocols {
                    let pw_pill = pill_width(lbl);
                    let pr = Rect::new(fx, filter_y + 2.0, pw_pill, 24.0);
                    widgets::draw_filter_pill(
                        &self.painter,
                        &t,
                        self.hover_pos,
                        allow_hover,
                        &mut self.hit_regions,
                        pr,
                        lbl,
                        self.port_proto_filter == pf,
                        widgets::FilterPillStyle::InkCapsule,
                        FontStyle::Small,
                        UiAction::SetPortProtoFilter(pf),
                    );
                    fx += pw_pill + 4.0;
                }
                fx += 8.0;
                for (sf, lbl) in states {
                    let sw_pill = pill_width(lbl);
                    let sr = Rect::new(fx, filter_y + 2.0, sw_pill, 24.0);
                    widgets::draw_filter_pill(
                        &self.painter,
                        &t,
                        self.hover_pos,
                        allow_hover,
                        &mut self.hit_regions,
                        sr,
                        lbl,
                        self.port_state_filter == sf,
                        widgets::FilterPillStyle::InkCapsule,
                        FontStyle::Small,
                        UiAction::SetPortStateFilter(sf),
                    );
                    fx += sw_pill + 4.0;
                }

                // Hairline divider above port list (`border-t border-line`)
                let list_top = actions_y + bar_h + 10.0;
                let top_line_y = list_top.floor() + 0.5;
                self.painter
                    .draw_line(px, top_line_y, px + pw, top_line_y, 1.0, &t.border);

                let list_h = (body.y + body.h - list_top).max(1.0);
                self.list_scroll.viewport = Rect::new(body.x, list_top, body.w, list_h);

                if self.cached_port_items.is_empty() {
                    let status = state
                        .latest
                        .as_ref()
                        .map_or(velt_core::SampleStatus::NotRequested, |s| {
                            s.summary.port_status
                        });
                    let unfiltered = self.hunter_port_input.trim().is_empty()
                        && self.port_proto_filter == PortProtoFilter::All
                        && self.port_state_filter == PortStateFilter::All;
                    let empty_msg = empty_ports_message(status, unfiltered);
                    self.painter.draw_text(
                        empty_msg,
                        Rect::new(px, list_top + 60.0, pw, 28.0),
                        FontStyle::Body,
                        TextAlign::Center,
                        &t.text_2,
                    );
                    self.cached_ports = filtered_ports;
                    self.label_buf = label_buf;
                    return;
                }

                // ── 5. Virtualized Airy Port Rows (`Ports.tsx` 54px rows) ──
                let row_h = 52.0_f32;
                let top_pad = 6.0_f32;
                let bottom_pad = 24.0_f32;
                let mut group_keys = self.port_group_keys.iter();
                let branch = self.port_expand_anim.as_ref().and_then(|anim| {
                    self.cached_port_items
                        .iter()
                        .enumerate()
                        .find_map(|(i, item)| {
                            let PortDisplayItem::GroupHeader { count, .. } = item else {
                                return None;
                            };
                            let key = group_keys.next()?;
                            (anim.key == *key)
                                .then(|| anim.layout(i, *count, row_h, self.animation_time()))
                        })
                });
                let extent = branch.map_or(0.0, |b| -b.hiding_height());
                let total_h =
                    top_pad + self.cached_port_items.len() as f32 * row_h + bottom_pad + extent;
                self.list_scroll.content_h = total_h;
                self.list_scroll.clamp(list_h, total_h);
                let scroll_y = self.list_scroll.offset;

                let compact = pw < 580.0;
                let port_w = 82.0;
                let proto_w = if compact { 0.0 } else { 58.0 };
                let scope_w = if compact { 0.0 } else { 156.0 };
                let pid_w = if compact { 0.0 } else { 68.0 };
                let act_w = 156.0;
                let proc_w = (pw - port_w - proto_w - scope_w - pid_w - act_w - 24.0).max(100.0);

                let hit_start = self.hit_regions.len();
                let dbl_start = self.dbl_regions.len();
                let rclick_start = self.rclick_regions.len();
                let _clip = self.painter.push_clip(self.list_scroll.viewport);

                let port_items = std::mem::take(&mut self.cached_port_items);
                let port_keys = std::mem::take(&mut self.cached_port_keys);
                let port_group_keys = std::mem::take(&mut self.port_group_keys);

                let first = ((scroll_y - top_pad) / row_h).floor().max(0.0) as usize;
                let mut group_key_idx = port_items[..first.min(port_items.len())]
                    .iter()
                    .filter(|item| matches!(item, PortDisplayItem::GroupHeader { .. }))
                    .count();
                let rows_top = list_top + top_pad - scroll_y;
                let parent_bottom =
                    branch.map_or(0.0, |b| rows_top + (b.parent + 1) as f32 * row_h);
                let mut branch_frame = table_disclosure::BranchFrame::with_parent_bottom(
                    branch,
                    self.list_scroll.viewport,
                    parent_bottom,
                );
                let first = if branch.is_some() { 0 } else { first };
                if branch.is_some() {
                    group_key_idx = 0;
                }
                for (idx, item) in port_items.iter().enumerate().skip(first) {
                    let row_frame = branch_frame.row(idx, rows_top + idx as f32 * row_h, row_h);
                    let y = row_frame.y;
                    if y > list_top + list_h {
                        if row_frame.suppress_hits {
                            continue;
                        }
                        break;
                    }
                    if y + row_h < list_top
                        || row_frame.opacity <= 0.0
                        || row_frame.crop.is_some_and(|r| r.h <= 0.0)
                    {
                        if matches!(item, PortDisplayItem::GroupHeader { .. }) {
                            group_key_idx += 1;
                        }
                        continue;
                    }
                    let rr = Rect::new(px - 10.0, y, pw + 20.0, row_h);
                    let _row_clip = row_frame.crop.map(|r| self.painter.push_clip(r));
                    let _opacity = row_frame.opacity_layer(&self.painter);
                    let checkpoint = row_frame.checkpoint(self);
                    if let PortDisplayItem::GroupHeader {
                        process_name,
                        pid,
                        count,
                        expanded,
                    } = item
                    {
                        let current_group_key = port_group_keys.get(group_key_idx).cloned();
                        group_key_idx += 1;
                        let hovered =
                            allow_hover && rr.contains(self.hover_pos.0, self.hover_pos.1);
                        if hovered {
                            self.painter.fill_rounded_rect(rr, 8.0, &t.hover);
                        }
                        let chev_t = row_frame.chevron.unwrap_or(f32::from(*expanded));
                        widgets::draw_chevron_t(
                            &self.painter,
                            Rect::new(px, (y + (row_h - 14.0) * 0.5).round(), 14.0, 14.0),
                            chev_t,
                            if hovered { t.text_1 } else { t.text_2 },
                        );
                        let exe_path = state
                            .latest
                            .as_ref()
                            .and_then(|s| {
                                self.process_indices
                                    .get(pid)
                                    .and_then(|&i| s.processes.get(i))
                            })
                            .map(|proc| proc.exe_path.as_ref())
                            .unwrap_or("");
                        self.draw_process_icon(
                            exe_path,
                            Rect::new(px + 20.0, (y + (row_h - 18.0) * 0.5).round(), 18.0, 18.0),
                        );
                        let title = format_text(
                            &mut label_buf,
                            format_args!(
                                "{process_name}  ·  {count} {}  ·  PID {pid}",
                                hs.group_conns_suffix
                            ),
                        );
                        self.painter.draw_text(
                            title,
                            Rect::new(px + 46.0, y, (pw - 56.0).max(40.0), row_h),
                            FontStyle::BodyMedium,
                            TextAlign::Left,
                            &t.text_1,
                        );
                        if let Some(key) = current_group_key {
                            self.push_hit(rr, UiAction::TogglePortGroup(key));
                        }
                        continue;
                    }

                    let PortDisplayItem::Port(index) = *item else {
                        continue;
                    };
                    let Some(p) = state.latest.as_ref().and_then(|s| s.ports.get(index)) else {
                        continue;
                    };
                    let is_ctx = self.is_context_hunter_port(p);
                    let hovered = allow_hover && rr.contains(self.hover_pos.0, self.hover_pos.1);
                    if hovered || is_ctx {
                        self.painter.fill_rounded_rect(rr, 8.0, &t.hover);
                    }

                    let mut vx = px;
                    // 1) Prominent Port Number (`:5173`)
                    let port_lbl = format_text(&mut label_buf, format_args!(":{}", p.local_port));
                    self.painter.draw_text(
                        port_lbl,
                        Rect::new(vx, y, port_w, row_h),
                        FontStyle::BodyMedium,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    vx += port_w;

                    // 2) Protocol + Exposure Scope (`!compact`)
                    if !compact {
                        let is_v6 = p.local_addr.contains(':');
                        let proto_txt = match (p.protocol, is_v6) {
                            (PortProtocol::Tcp, false) => "TCP",
                            (PortProtocol::Tcp, true) => "TCPv6",
                            (PortProtocol::Udp, false) => "UDP",
                            (PortProtocol::Udp, true) => "UDPv6",
                        };
                        self.painter.draw_text(
                            proto_txt,
                            Rect::new(vx, y, proto_w, row_h),
                            FontStyle::SmallMono,
                            TextAlign::Left,
                            &t.text_2,
                        );
                        vx += proto_w;

                        let lan = is_wildcard_port_address(&p.local_addr);
                        let scope_lbl = if lan {
                            if is_en {
                                "All interfaces"
                            } else {
                                "所有接口"
                            }
                        } else if is_en {
                            "Specific address"
                        } else {
                            "指定地址"
                        };
                        self.painter.draw_text(
                            scope_lbl,
                            Rect::new(vx, y + 9.0, scope_w - 8.0, 18.0),
                            FontStyle::Small,
                            TextAlign::Left,
                            if lan { &t.text_1 } else { &t.text_3 },
                        );
                        let sub_addr = format_text(
                            &mut self.fmt_buf,
                            format_args!("{} · {}", p.local_addr, p.state),
                        );
                        self.painter.draw_text(
                            sub_addr,
                            Rect::new(vx, y + 28.0, scope_w - 8.0, 16.0),
                            FontStyle::SmallMono,
                            TextAlign::Left,
                            &t.text_3,
                        );
                        vx += scope_w;
                    }

                    // 3) Process Icon + Name
                    let process = state.latest.as_ref().and_then(|s| {
                        self.process_indices
                            .get(&p.pid)
                            .and_then(|&i| s.processes.get(i))
                    });
                    let create_time = process
                        .filter(|sample| sample.pid == p.pid && sample.create_time > 0)
                        .map(|sample| sample.create_time);
                    let can_end = p.pid > 4 && create_time.is_some();
                    let exe_path = process.map(|proc| proc.exe_path.as_ref()).unwrap_or("");
                    self.draw_process_icon(
                        exe_path,
                        Rect::new(vx, (y + (row_h - 18.0) * 0.5).round(), 18.0, 18.0),
                    );
                    self.painter.draw_text(
                        &p.process_name,
                        Rect::new(vx + 26.0, y, (proc_w - 28.0).max(40.0), row_h),
                        FontStyle::BodyMedium,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    vx += proc_w;

                    // 4) PID (`!compact`)
                    if !compact {
                        self.painter.draw_text(
                            format_text(&mut label_buf, format_args!("{}", p.pid)),
                            Rect::new(vx, y, pid_w - 8.0, row_h),
                            FontStyle::Mono,
                            TextAlign::Right,
                            &t.text_3,
                        );
                    }

                    // 5) Actions ("Details" + "End process" / "System port")
                    let actions = [
                        InlineAction {
                            label: hs.btn_view_details,
                            width: 54.0,
                            danger: false,
                            enabled: create_time.is_some(),
                        },
                        InlineAction {
                            label: if can_end {
                                hs.btn_end_locker
                            } else if p.pid <= 4 {
                                hs.btn_protected
                            } else {
                                hs.btn_unverified
                            },
                            width: 88.0,
                            danger: true,
                            enabled: can_end,
                        },
                    ];
                    let pid = p.pid;
                    table::draw_inline_actions(
                        &self.painter,
                        &t,
                        &mut self.hit_regions,
                        px + pw - act_w,
                        act_w,
                        rr,
                        6.0,
                        &actions,
                        &mut |i| {
                            if i == 0 {
                                create_time.map(|created| UiAction::LocatePortPid(pid, created))
                            } else {
                                create_time.filter(|_| can_end).and_then(|created| {
                                    port_keys
                                        .get(idx)
                                        .and_then(|k| k.as_ref())
                                        .cloned()
                                        .map(|key| UiAction::KillPortPid(key, created))
                                })
                            }
                        },
                    );
                    if let Some(created) = create_time {
                        self.dbl_regions.push(DoubleClickRegion {
                            rect: rr,
                            action: DoubleClickAction::OpenProInspectorInstance(pid, created),
                        });
                    }
                    let title_start = self.context_titles.len();
                    let _ = write!(
                        self.context_titles,
                        ":{} · {}",
                        p.local_port, p.process_name
                    );
                    let local_addr = if let Some(cached) = self
                        .port_addr_cache
                        .iter()
                        .find(|addr| addr.as_ref() == p.local_addr.as_str())
                    {
                        Arc::clone(cached)
                    } else {
                        let addr: Arc<str> = Arc::from(p.local_addr.as_str());
                        self.port_addr_cache.push(Arc::clone(&addr));
                        addr
                    };
                    self.rclick_regions.push(RClickRegion {
                        rect: rr,
                        title: title_start..self.context_titles.len(),
                        target: ContextTarget::HunterPort {
                            create_time,
                            key: PortKey {
                                protocol: p.protocol,
                                local_addr,
                                local_port: p.local_port,
                                pid: p.pid,
                            },
                            is_tcp: p.protocol == PortProtocol::Tcp,
                        },
                    });
                    if let Some(checkpoint) = checkpoint {
                        self.discard_table_hits(checkpoint);
                    }
                }
                if self.context_menu.open
                    && let Some(ContextAnchor::HunterPort(key)) = &self.context_menu.anchor
                    && state.latest.as_ref().is_none_or(|snap| {
                        !filtered_ports
                            .iter()
                            .any(|&i| snap.ports.get(i).is_some_and(|p| key.matches(p)))
                    })
                {
                    self.close_context_menu();
                    self.show_toast(velt_core::i18n::strings().ui_hunter.toast_port_missing);
                }
                drop(_clip);
                self.clip_regions_since(
                    hit_start,
                    dbl_start,
                    rclick_start,
                    self.list_scroll.viewport,
                );
                self.draw_scrollbar();
                self.cached_port_items = port_items;
                self.cached_port_keys = port_keys;
                self.port_group_keys = port_group_keys;
                self.cached_ports = filtered_ports;
            }
        }
        self.label_buf = label_buf;
    }
}
