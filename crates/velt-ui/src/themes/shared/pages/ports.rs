//! Fluent "Locks & ports" page (prototype `fluent/Ports.tsx`), mapped onto
//! the existing hunter/port state and actions.

use std::fmt::Write as _;
use std::sync::Arc;

use crate::painter::{FontStyle, Rect, TextAlign};
use crate::themes::shared::kit::{self, BASE, BASE_SEMI, Icon, SMALL, tr};
use crate::themes::shared::tokens::RADIUS_XL;
use crate::{
    ContextAnchor, ContextTarget, DoubleClickAction, DoubleClickRegion, FocusedInput, HunterMode,
    PortKey, RClickRegion, UiAction, VeltUi,
};
use velt_core::{PortProtocol, SampleStatus};
use velt_state::{AppState, PortStateFilter, is_wildcard_port_address};

fn cycle_dropdown(ui: &mut VeltUi, r: Rect, value: &str, action: UiAction) {
    let t = ui.theme;
    let hov = kit::hovered(ui, r);
    let bg = if hov { t.control_hover } else { t.control };
    ui.painter.fill_rounded_rect(r, 4.0, &bg);
    ui.painter.stroke_rounded_rect(r, 4.0, 1.0, &t.control_line);
    if !hov {
        ui.painter.draw_line(
            r.x + 2.0,
            r.y + r.h - 0.5,
            r.x + r.w - 2.0,
            r.y + r.h - 0.5,
            1.0,
            &t.control_edge,
        );
    }
    kit::draw_ellipsis(
        ui,
        value,
        Rect::new(r.x + 11.0, r.y, (r.w - 34.0).max(20.0), r.h),
        BASE,
        TextAlign::Left,
        &t.text_1,
    );
    kit::draw_icon(
        ui,
        Icon::ChevronDown,
        Rect::new(r.x + r.w - 24.0, r.y + 9.0, 14.0, 14.0),
        kit::alpha(t.text_1, 0.7),
    );
    ui.push_hit(r, action);
}

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let t = ui.theme;
    let mode = ui.hunter_mode;
    let is_ports = mode == HunterMode::Port;
    let is_en = kit::is_en();

    // Header actions: flush DNS + export (ports mode only).
    let flush_l = tr("刷新 DNS", "Flush DNS");
    let export_l = tr("导出", "Export");
    let group_l = tr("按应用分组", "Group by app");
    let w_flush = kit::button_width(ui, flush_l, Some(Icon::Restart), false);
    let w_export = kit::button_width(ui, export_l, Some(Icon::Download), false);
    let w_group = kit::button_width(ui, group_l, None, false);
    let left = area.x + 24.0;
    let right = area.x + area.w - 24.0;
    let title = tr("占用与端口", "Locks & ports");
    let title_font = if ui.is_neutral() {
        kit::NTITLE
    } else {
        kit::TITLE
    };
    let stack_actions = is_ports
        && right - left
            < ui.painter.measure_text_width(title, title_font)
                + w_group
                + w_flush
                + w_export
                + 24.0;
    let header_bottom = kit::page_header(ui, area, title, None, 32.0);
    let by = if stack_actions {
        header_bottom - 6.0
    } else {
        area.y + 16.0
    };
    let content_y = if stack_actions {
        by + 44.0
    } else {
        header_bottom
    };
    let export_r = Rect::new(right - w_export, by, w_export, 32.0);
    let flush_r = Rect::new(export_r.x - 4.0 - w_flush, by, w_flush, 32.0);
    let group_r = Rect::new(flush_r.x - 4.0 - w_group, by, w_group, 32.0);

    if is_ports {
        if ui.port_group_by_app {
            ui.painter.fill_rounded_rect(group_r, 4.0, &t.selected);
        }
        kit::button(
            ui,
            group_r,
            group_l,
            None,
            kit::ButtonTone::Subtle,
            false,
            true,
            UiAction::TogglePortGroupByApp,
        );
        kit::button(
            ui,
            flush_r,
            flush_l,
            Some(Icon::Restart),
            kit::ButtonTone::Subtle,
            false,
            true,
            UiAction::FlushDnsCache,
        );
        kit::button(
            ui,
            export_r,
            export_l,
            Some(Icon::Download),
            kit::ButtonTone::Subtle,
            false,
            state.latest.as_ref().is_some_and(|s| !s.ports.is_empty()),
            UiAction::ExportCsv(crate::ActiveTab::Hunter),
        );
    }

    // Bar: selector tabs + filters + search.
    let bar_y = content_y - 2.0;
    let tabs: [(&str, Option<u32>); 2] = [
        (tr("监听端口", "Listening ports"), None),
        (tr("文件占用", "File locks"), None),
    ];
    let selected = if is_ports { 0 } else { 1 };
    let tabs_r = kit::selector_tabs(ui, left, bar_y, &tabs, selected, |i| {
        UiAction::SetHunterMode(if i == 0 {
            HunterMode::Port
        } else {
            HunterMode::File
        })
    });

    if is_ports {
        let scope_labels = [
            tr("全部绑定", "Any binding"),
            tr("所有接口", "All interfaces"),
            tr("指定地址", "Specific address"),
        ];
        let proto_labels = [tr("全部协议", "Any protocol"), "TCP", "UDP"];
        let state_labels = [tr("全部状态", "Any state"), "LISTENING", "BOUND"];
        let scope = ui.fluent.ports_scope.min(2) as usize;
        let proto = ui.fluent.ports_proto.min(2) as usize;
        let state_filter = ui.port_state_filter;
        let state_idx = match state_filter {
            PortStateFilter::All => 0,
            PortStateFilter::Listening => 1,
            PortStateFilter::Bound => 2,
        };
        let states = [
            PortStateFilter::All,
            PortStateFilter::Listening,
            PortStateFilter::Bound,
        ];
        let filters = [
            (
                &state_labels,
                state_idx,
                UiAction::SetPortStateFilter(states[(state_idx + 1) % 3]),
            ),
            (
                &scope_labels,
                scope,
                UiAction::FluentPortsScope(((scope + 1) % 3) as u8),
            ),
            (
                &proto_labels,
                proto,
                UiAction::FluentPortsProto(((proto + 1) % 3) as u8),
            ),
        ];
        // Keep active filters on screen after resizing. Measure their longest
        // value so cycling a filter never moves its neighbours.
        let widths = filters.each_ref().map(|(labels, _, _)| {
            labels
                .iter()
                .map(|l| ui.painter.measure_text_width(l, BASE))
                .fold(0.0, f32::max)
                .ceil()
                + 38.0
        });
        let filter_w = widths.iter().sum::<f32>() + 16.0;
        let search_w = 220.0_f32.min(((right - left) * 0.38).max(152.0));
        let inline_x = tabs_r.x + tabs_r.w + 12.0;
        let mut search_y = bar_y + (tabs_r.h - 32.0) * 0.5;
        let mut filter_y = search_y;
        let mut filter_x = right - search_w - 8.0 - filter_w;
        if filter_x < inline_x {
            if right - search_w < inline_x {
                search_y = tabs_r.y + tabs_r.h + 8.0;
            }
            filter_y = search_y + 40.0;
            filter_x = left;
        }
        let search_r = Rect::new(right - search_w, search_y, search_w, 32.0);
        for ((labels, selected, action), width) in filters.into_iter().zip(widths) {
            if filter_x > left && filter_x + width > right {
                filter_x = left;
                filter_y += 40.0;
            }
            let rect = Rect::new(filter_x, filter_y, width.min(right - filter_x), 32.0);
            cycle_dropdown(ui, rect, labels[selected], action);
            filter_x += width + 8.0;
        }
        let controls_bottom = (filter_y + 32.0)
            .max(search_y + 32.0)
            .max(tabs_r.y + tabs_r.h);
        let query = std::mem::take(&mut ui.hunter_port_input);
        kit::text_box(
            ui,
            search_r,
            query.as_str(),
            tr("端口号或程序名", "Port or app name"),
            FocusedInput::HunterPort,
            UiAction::FocusHunterInput,
            Some(UiAction::ClearHunterPort),
        );
        ui.hunter_port_input = query;

        // Quick-port shortcuts (80 / 443 / 3000 / 5173 / 8080 / 5432 / 6379).
        let quick_h = if area.w >= 700.0 { 36.0 } else { 0.0 };
        if quick_h > 0.0 {
            let mut qx = area.x + 24.0;
            let qy = controls_bottom + 4.0;
            let label = tr("常用端口", "Common ports");
            let lw = ui.painter.measure_text_width(label, SMALL);
            ui.painter.draw_text(
                label,
                Rect::new(qx, qy, lw + 4.0, 28.0),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
            qx += lw + 12.0;
            for port in [80u16, 443, 3000, 5173, 8080, 5432, 6379] {
                let mut pb = kit::StackFmt::<8>::new();
                let _ = write!(pb, "{port}");
                let bw = kit::button_width(ui, pb.as_str(), None, false);
                if qx + bw > area.x + area.w - 24.0 {
                    break;
                }
                kit::button(
                    ui,
                    Rect::new(qx, qy, bw, 28.0),
                    pb.as_str(),
                    None,
                    kit::ButtonTone::Subtle,
                    false,
                    true,
                    UiAction::SelectQuickPort(port),
                );
                qx += bw + 4.0;
            }
        }

        let list_top = controls_bottom + quick_h + 8.0;
        let list_r = Rect::new(
            area.x + 24.0,
            list_top,
            (area.w - 48.0).max(80.0),
            (area.y + area.h - 16.0 - list_top).max(40.0),
        );
        let row_h = 44.0;
        let mut indices = std::mem::take(&mut ui.fluent.port_indices);
        ui.collect_filtered_port_indices(state, &mut indices);
        // Index by snapshot position, not by display row: grouping and filtering can reorder rows.
        if ui.fluent.port_rev != Some(state.view_rev) {
            let n = state.latest.as_ref().map_or(0, |s| s.ports.len());
            ui.fluent.port_keys.clear();
            ui.fluent.port_keys.resize(n, None);
            ui.fluent.group_names.clear();
            ui.fluent.group_names.resize(n, None);
            ui.fluent.port_rev = Some(state.view_rev);
        }
        let query = ui.hunter_port_input.trim();
        let port_status = state
            .latest
            .as_ref()
            .map_or(SampleStatus::NotRequested, |s| s.summary.port_status);
        let force_expand = !query.is_empty();
        let unfiltered =
            !force_expand && scope == 0 && proto == 0 && state_filter == PortStateFilter::All;
        let unobserved_port = query
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|&n| {
                n != 0
                    && state.latest.as_ref().is_some_and(|s| {
                        port_status == SampleStatus::Ready
                            && !s.ports.iter().any(|p| p.local_port == n)
                    })
            });
        if ui.context_menu.open
            && let Some(ContextAnchor::HunterPort(key)) = &ui.context_menu.anchor
            && state
                .latest
                .as_ref()
                .is_none_or(|snap| !indices.iter().any(|&i| key.matches(&snap.ports[i])))
        {
            ui.close_context_menu();
            ui.show_toast(velt_core::i18n::strings().ui_hunter.toast_port_missing);
        }
        let count = indices.len();
        let mut rows = std::mem::take(&mut ui.fluent.port_rows);
        rows.clear();
        let mut animated_group = None;
        if ui.port_group_by_app {
            if let Some(snap) = &state.latest {
                fn ci_cmp(a: &str, b: &str) -> std::cmp::Ordering {
                    a.bytes()
                        .map(|x| x.to_ascii_lowercase())
                        .cmp(b.bytes().map(|x| x.to_ascii_lowercase()))
                }
                indices.sort_unstable_by(|&a, &b| {
                    ci_cmp(&snap.ports[a].process_name, &snap.ports[b].process_name)
                        .then_with(|| snap.ports[a].local_port.cmp(&snap.ports[b].local_port))
                });
                let now = ui.animation_time();
                let mut i = 0usize;
                while i < indices.len() {
                    let name = snap.ports[indices[i]].process_name.as_str();
                    let mut j = i + 1;
                    while j < indices.len()
                        && snap.ports[indices[j]]
                            .process_name
                            .eq_ignore_ascii_case(name)
                    {
                        j += 1;
                    }
                    let key: &str = ui.fluent.group_names[indices[i]]
                        .get_or_insert_with(|| Arc::from(velt_core::to_lowercase_unicode(name)));
                    let expanded = force_expand || ui.expanded_port_groups.contains(key);
                    let anim = ui
                        .port_expand_anim
                        .as_ref()
                        .filter(|a| !force_expand && a.matches(key, expanded));
                    if let Some(a) = anim {
                        animated_group = Some(a.layout(rows.len(), j - i, row_h, now));
                    }
                    rows.push((true, indices[i], j - i, expanded));
                    if expanded || anim.is_some() {
                        for &idx in &indices[i..j] {
                            rows.push((false, idx, 0, false));
                        }
                    }
                    i = j;
                }
            }
        } else {
            for &idx in &indices {
                rows.push((false, idx, 0, false));
            }
        }
        let row_count = rows.len();
        let hit_start = ui.hit_regions.len();
        let dbl_start = ui.dbl_regions.len();
        let rclick_start = ui.rclick_regions.len();
        let viewport = list_r;
        let header_h = 40.0;
        let wide = viewport.w >= 860.0;
        let slim = viewport.w < 560.0;
        let content_h =
            header_h + row_count as f32 * row_h - animated_group.map_or(0.0, |b| b.hiding_height());
        let scroll = kit::begin_scroll(ui, viewport, content_h);
        let card_r = Rect::new(viewport.x, viewport.y, viewport.w, viewport.h);
        kit::card_fill(ui, card_r, RADIUS_XL);
        let _clip = ui.painter.push_clip(viewport);

        let port_w = 74.0;
        let proto_w = ui
            .painter
            .measure_text_width(tr("协议", "Protocol"), SMALL)
            .ceil()
            + 16.0;
        let addr_w = if wide { 150.0 } else { 0.0 };
        let bind_w = if slim {
            0.0
        } else {
            16.0 + ui
                .painter
                .measure_text_width(tr("指定地址", "Specific address"), SMALL)
                .ceil()
        };
        let pid_w = if wide { 76.0 } else { 0.0 };
        let show_action = viewport.w >= 400.0;
        let act_w = if show_action { 96.0 } else { 0.0 };
        let mut cx = viewport.x + 16.0;
        let port_x = cx;
        cx += port_w;
        let proto_x = cx;
        cx += proto_w;
        let addr_x = cx;
        cx += addr_w;
        let bind_x = cx;
        cx += bind_w;
        let app_x = cx;
        let app_w = (viewport.x + viewport.w - 12.0 - act_w - pid_w - app_x).max(80.0);
        let pid_x = app_x + app_w;
        let act_x = pid_x + pid_w;

        let head_r = Rect::new(viewport.x, viewport.y, viewport.w, header_h);
        ui.painter
            .fill_rect(head_r, &kit::mix(ui.theme.card, ui.theme.surface, 0.35));
        ui.painter.draw_line(
            head_r.x,
            head_r.y + header_h - 0.5,
            head_r.x + head_r.w,
            head_r.y + header_h - 0.5,
            1.0,
            &t.border,
        );
        let header_texts: [(f32, f32, &str); 6] = [
            (port_x, port_w - 16.0, tr("端口", "Port")),
            (proto_x, proto_w, tr("协议", "Protocol")),
            (addr_x, addr_w, tr("地址", "Address")),
            (bind_x, bind_w, tr("绑定", "Binding")),
            (app_x, app_w, tr("程序", "App")),
            (pid_x, (pid_w - 16.0_f32).max(0.0), "PID"),
        ];
        for (x, w, label) in header_texts {
            if w > 0.0 {
                ui.painter.draw_text(
                    label,
                    Rect::new(x, head_r.y, w, header_h),
                    SMALL,
                    if x == port_x || label == "PID" {
                        TextAlign::Right
                    } else {
                        TextAlign::Left
                    },
                    &t.text_2,
                );
            }
        }

        let rows_top = viewport.y + header_h - scroll;
        let rows_viewport = Rect::new(
            viewport.x,
            viewport.y + header_h,
            viewport.w,
            (viewport.h - header_h).max(0.0),
        );
        let _rows_clip = ui.painter.push_clip(rows_viewport);
        let parent_bottom =
            animated_group.map_or(0.0, |b| rows_top + (b.parent + 1) as f32 * row_h);
        let mut branch_frame = crate::table_disclosure::BranchFrame::with_parent_bottom(
            animated_group,
            rows_viewport,
            parent_bottom,
        );
        let first = if animated_group.is_some() {
            0
        } else {
            (scroll / row_h).floor() as usize
        };
        for (pos, &(is_header, port_idx, group_count, group_open)) in
            rows.iter().enumerate().skip(first)
        {
            let row_frame = branch_frame.row(pos, rows_top + pos as f32 * row_h, row_h);
            let rr = Rect::new(viewport.x, row_frame.y.round(), viewport.w, row_h);
            if rr.y > viewport.y + viewport.h {
                if row_frame.suppress_hits {
                    continue;
                }
                break;
            }
            if rr.y + rr.h < rows_viewport.y
                || row_frame.opacity <= 0.0
                || row_frame.crop.is_some_and(|r| r.h <= 0.0)
            {
                continue;
            }
            let _row_clip = row_frame.crop.map(|r| ui.painter.push_clip(r));
            let _opacity = row_frame.opacity_layer(&ui.painter);
            let checkpoint = row_frame.checkpoint(ui);
            if is_header {
                if let Some(snap) = &state.latest {
                    let p = &snap.ports[port_idx];
                    let hov = kit::hovered(ui, rr);
                    if hov {
                        ui.painter.fill_rect(rr, &t.subtle);
                    }
                    crate::components::widgets::draw_chevron_t(
                        &ui.painter,
                        Rect::new(rr.x + 12.0, rr.y + 15.0, 14.0, 14.0),
                        row_frame.chevron.unwrap_or(f32::from(group_open)),
                        t.text_2,
                    );
                    let mut gf = kit::StackFmt::<160>::new();
                    let _ = write!(gf, "{} ({group_count})", p.process_name);
                    kit::draw_ellipsis(
                        ui,
                        gf.as_str(),
                        Rect::new(rr.x + 34.0, rr.y, (rr.w - 48.0).max(80.0), row_h),
                        BASE_SEMI,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    if let Some(key) = ui.fluent.group_names[port_idx].clone() {
                        ui.push_hit(rr, UiAction::TogglePortGroup(key));
                    }
                }
                continue;
            }
            if let Some(snap) = &state.latest {
                let p = &snap.ports[port_idx];
                if kit::hovered(ui, rr) || ui.is_context_hunter_port(p) {
                    ui.painter.fill_rect(rr, &t.subtle);
                }
                let mut f = kit::StackFmt::<16>::new();
                let _ = write!(f, "{}", p.local_port);
                ui.painter.draw_text(
                    f.as_str(),
                    Rect::new(port_x, rr.y, port_w - 16.0, row_h),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &t.text_1,
                );
                let protocol = match (p.protocol, p.local_addr.contains(':')) {
                    (PortProtocol::Tcp, false) => "TCP",
                    (PortProtocol::Tcp, true) => "TCPv6",
                    (PortProtocol::Udp, false) => "UDP",
                    (PortProtocol::Udp, true) => "UDPv6",
                };
                ui.painter.draw_text(
                    protocol,
                    Rect::new(proto_x, rr.y, proto_w, row_h),
                    SMALL,
                    TextAlign::Left,
                    &t.text_2,
                );
                if wide {
                    kit::draw_ellipsis(
                        ui,
                        &p.local_addr,
                        Rect::new(addr_x, rr.y, addr_w, row_h),
                        FontStyle::SmallMono,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
                if !slim {
                    let wildcard = is_wildcard_port_address(&p.local_addr);
                    ui.painter.draw_text(
                        if wildcard {
                            tr("所有接口", "All interfaces")
                        } else {
                            tr("指定地址", "Specific address")
                        },
                        Rect::new(bind_x, rr.y, bind_w - 12.0, row_h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
                let proc = ui
                    .process_indices
                    .get(&p.pid)
                    .and_then(|&i| snap.processes.get(i));
                let create_time = proc
                    .filter(|sample| sample.pid == p.pid && sample.create_time > 0)
                    .map(|sample| sample.create_time);
                let key = ui.fluent.port_keys[port_idx]
                    .get_or_insert_with(|| Arc::new(PortKey::from_port(p)))
                    .clone();
                if let Some(q) = proc {
                    ui.draw_process_icon(&q.exe_path, Rect::new(app_x, rr.y + 13.0, 18.0, 18.0));
                }
                let app_name_x = if proc.is_some() { app_x + 26.0 } else { app_x };
                let name_r =
                    Rect::new(app_name_x, rr.y, (pid_x - app_name_x - 8.0).max(0.0), row_h);
                let locate_hit = Rect::new(app_x, rr.y, (app_w - 4.0).max(0.0), row_h);
                let locate_hover = create_time.is_some() && kit::hovered(ui, locate_hit);
                kit::draw_ellipsis(
                    ui,
                    &p.process_name,
                    name_r,
                    BASE,
                    TextAlign::Left,
                    if locate_hover { &t.accent } else { &t.text_1 },
                );
                if let Some(created) = create_time {
                    ui.push_hit(locate_hit, UiAction::LocatePortPid(p.pid, created));
                    ui.dbl_regions.push(DoubleClickRegion {
                        rect: rr,
                        action: DoubleClickAction::OpenProInspectorInstance(p.pid, created),
                    });
                }
                if wide {
                    let mut pf = kit::StackFmt::<16>::new();
                    let _ = write!(pf, "{}", p.pid);
                    ui.painter.draw_text(
                        pf.as_str(),
                        Rect::new(pid_x, rr.y, pid_w - 16.0, row_h),
                        FontStyle::SmallMono,
                        TextAlign::Right,
                        &t.text_2,
                    );
                }
                if show_action {
                    let hs = &velt_core::i18n::strings().ui_hunter;
                    let end = create_time.filter(|_| p.pid > 4);
                    let label = if end.is_some() {
                        tr("结束程序…", "End app…")
                    } else if p.pid <= 4 {
                        hs.btn_protected
                    } else {
                        hs.btn_unverified
                    };
                    kit::button(
                        ui,
                        Rect::new(act_x, rr.y + 8.0, 84.0, 28.0),
                        label,
                        None,
                        kit::ButtonTone::Standard,
                        true,
                        end.is_some(),
                        end.map_or(UiAction::None, |created| {
                            UiAction::KillPortPid(key.clone(), created)
                        }),
                    );
                }
                let title_start = ui.context_titles.len();
                let _ = write!(ui.context_titles, ":{} · {}", p.local_port, p.process_name);
                ui.rclick_regions.push(RClickRegion {
                    rect: rr,
                    title: title_start..ui.context_titles.len(),
                    target: ContextTarget::HunterPort {
                        create_time,
                        key: (*key).clone(),
                        is_tcp: p.protocol == PortProtocol::Tcp,
                    },
                });
            }
            if let Some(checkpoint) = checkpoint {
                ui.discard_table_hits(checkpoint);
            }
        }
        if count == 0 {
            let mut message = kit::StackFmt::<96>::new();
            let label = if let Some(port) = unobserved_port {
                if is_en {
                    let _ = write!(message, "No endpoint observed on port {port}.");
                } else {
                    let _ = write!(message, "未采样到使用端口 {port} 的端点。");
                }
                message.as_str()
            } else {
                crate::tabs::hunter::empty_ports_message(port_status, unfiltered)
            };
            kit::draw_ellipsis(
                ui,
                label,
                Rect::new(
                    rows_viewport.x + 12.0,
                    rows_viewport.y + (rows_viewport.h - 24.0).max(0.0) * 0.45,
                    rows_viewport.w - 24.0,
                    24.0,
                ),
                BASE,
                TextAlign::Center,
                &t.text_2,
            );
        }
        ui.fluent.port_indices = indices;
        ui.fluent.port_rows = rows;
        ui.clip_regions_since(hit_start, dbl_start, rclick_start, rows_viewport);
        return;
    }

    // ── File locks mode ─────────────────────────────────────────────────────
    let content_x = area.x + 24.0;
    let content_w = (area.w - 48.0).max(80.0);
    let mut y = content_y + 44.0;
    let first_use = !ui.hunter_query_pending
        && ui.hunter_queried_path.is_none()
        && ui.hunter_error.is_none()
        && ui.hunter_lockers.is_empty();
    let btn_l = tr("检查占用", "Check locks");
    let pick_file = tr("选择文件", "Pick file");
    let pick_folder = tr("选择文件夹", "Pick folder");
    let run_w = kit::button_width(ui, btn_l, None, false);
    let pf_w = kit::button_width(ui, pick_file, None, false);
    let pdir_w = kit::button_width(ui, pick_folder, None, false);
    let pad = if first_use { 16.0 } else { 0.0 };
    let tool_w = content_w - pad * 2.0;
    let buttons_inline = tool_w >= run_w + pf_w + pdir_w + 16.0 + 164.0;
    let form_y = if first_use {
        let card = Rect::new(
            content_x,
            y,
            content_w,
            if buttons_inline { 152.0 } else { 194.0 },
        );
        kit::card_fill(ui, card, RADIUS_XL);
        let badge = Rect::new(card.x + (card.w - 32.0) * 0.5, card.y + 12.0, 32.0, 32.0);
        ui.painter.fill_rounded_rect(badge, 8.0, &t.subtle);
        kit::draw_icon(
            ui,
            Icon::Glyph(crate::painter::UiGlyph::Folder),
            Rect::new(badge.x + 7.0, badge.y + 7.0, 18.0, 18.0),
            t.text_1,
        );
        ui.painter.draw_text(
            tr("把文件或文件夹拖进来", "Drop a file or folder here"),
            Rect::new(card.x + 12.0, card.y + 51.0, card.w - 24.0, 22.0),
            BASE_SEMI,
            TextAlign::Center,
            &t.text_1,
        );
        ui.painter.draw_text(
            tr(
                "查看哪些进程正在占用它",
                "See which processes are holding it open",
            ),
            Rect::new(card.x + 12.0, card.y + 76.0, card.w - 24.0, 18.0),
            SMALL,
            TextAlign::Center,
            &t.text_2,
        );
        y + 108.0
    } else {
        y
    };
    let button_y = form_y + if buttons_inline { 0.0 } else { 42.0 };
    let run_r = Rect::new(content_x + content_w - pad - run_w, button_y, run_w, 32.0);
    let pdir_r = Rect::new(run_r.x - 8.0 - pdir_w, button_y, pdir_w, 32.0);
    let pf_r = Rect::new(pdir_r.x - 8.0 - pf_w, button_y, pf_w, 32.0);
    let path_w = if buttons_inline {
        pf_r.x - content_x - pad - 12.0
    } else {
        tool_w
    };
    let path_r = Rect::new(content_x + pad, form_y, path_w, 32.0);
    let path_text = std::mem::take(&mut ui.hunter_file_input);
    kit::text_box(
        ui,
        path_r,
        path_text.as_str(),
        tr("文件或文件夹路径…", "File or folder path…"),
        FocusedInput::HunterFile,
        UiAction::FocusHunterInput,
        Some(UiAction::ClearHunterFile),
    );
    let has_path = !path_text.trim().is_empty();
    ui.hunter_file_input = path_text;
    kit::button(
        ui,
        pf_r,
        pick_file,
        None,
        kit::ButtonTone::Standard,
        false,
        true,
        UiAction::PickHunterFiles,
    );
    kit::button(
        ui,
        pdir_r,
        pick_folder,
        None,
        kit::ButtonTone::Standard,
        false,
        true,
        UiAction::PickHunterFolder,
    );
    kit::button(
        ui,
        run_r,
        btn_l,
        None,
        kit::ButtonTone::Accent,
        false,
        has_path && !ui.hunter_query_pending,
        UiAction::RunHunterFileCheck,
    );
    y = button_y + 44.0;
    if ui.hunter_query_pending {
        let status = Rect::new(content_x, y, content_w, 48.0);
        kit::begin_scroll(ui, Rect::new(content_x, y, content_w, 0.0), 0.0);
        kit::card_fill(ui, status, RADIUS_XL);
        ui.painter.draw_text(
            tr("正在检查占用…", "Checking for locks…"),
            status,
            BASE,
            TextAlign::Center,
            &t.text_2,
        );
        return;
    }
    if first_use {
        kit::begin_scroll(ui, Rect::new(content_x, y, content_w, 0.0), 0.0);
        return;
    }
    if ui.hunter_error.is_some() {
        let msg = std::mem::take(&mut ui.hunter_error);
        if let Some(m) = &msg {
            kit::info_bar(
                ui,
                Rect::new(content_x, y, content_w, 40.0),
                m.as_str(),
                kit::InfoTone::Warn,
            );
        }
        ui.hunter_error = msg;
        y += 48.0;
    }
    let row_h = 48.0;
    let content_h = if ui.hunter_lockers.is_empty() {
        64.0
    } else {
        ui.hunter_lockers.len() as f32 * row_h
    };
    let list_r = Rect::new(
        content_x,
        y,
        content_w,
        (area.y + area.h - 16.0 - y).max(0.0).min(content_h),
    );
    let scroll = kit::begin_scroll(ui, list_r, content_h);
    if list_r.h <= 0.0 || ui.hunter_error.is_some() {
        return;
    }
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    kit::card_fill(ui, list_r, RADIUS_XL);
    let _clip = ui.painter.push_clip(list_r);
    if ui.hunter_lockers.is_empty() {
        let msg = tr("未发现占用此路径的进程", "No locking processes found");
        ui.painter
            .draw_text(msg, list_r, BASE, TextAlign::Center, &t.text_2);
    } else {
        let first = (scroll / row_h).floor() as usize;
        let visible = (list_r.h / row_h).ceil() as usize + 2;
        let mut f = std::mem::take(&mut ui.fmt_buf);
        for i in first..(first + visible).min(ui.hunter_lockers.len()) {
            let row = &ui.hunter_lockers[i];
            let ry = list_r.y + i as f32 * row_h - scroll;
            let rr = Rect::new(list_r.x, ry.round(), list_r.w, row_h);
            if rr.y + rr.h <= list_r.y || rr.y >= list_r.y + list_r.h {
                continue;
            }
            if kit::hovered(ui, rr) {
                ui.painter.fill_rect(rr, &t.subtle);
            }
            ui.painter.draw_text(
                &row.process_name,
                Rect::new(rr.x + 16.0, rr.y + 6.0, (rr.w * 0.45).max(80.0), 20.0),
                BASE,
                TextAlign::Left,
                &t.text_1,
            );
            f.clear();
            if row.service_name.is_empty() {
                let _ = write!(f, "PID {} · {}", row.pid, row.matched_target);
            } else {
                let _ = write!(
                    f,
                    "PID {} · {} · {}",
                    row.pid, row.service_name, row.matched_target
                );
            }
            kit::draw_ellipsis(
                ui,
                f.as_str(),
                Rect::new(
                    rr.x + 16.0,
                    rr.y + 25.0,
                    (rr.w - if row.pid > 4 { 124.0 } else { 32.0 }).max(0.0),
                    16.0,
                ),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
            if row.pid > 4 {
                let end_r = Rect::new(rr.x + rr.w - 96.0, rr.y + 10.0, 84.0, 28.0);
                kit::button(
                    ui,
                    end_r,
                    tr("结束程序", "End app"),
                    None,
                    kit::ButtonTone::Standard,
                    true,
                    true,
                    UiAction::EndProcessPid(row.pid, row.create_time),
                );
            }
        }
        ui.fmt_buf = f;
    }
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, list_r);
    let _ = Icon::Check;
}
