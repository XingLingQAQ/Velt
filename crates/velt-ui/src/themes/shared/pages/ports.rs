//! Fluent "Locks & ports" page (prototype `fluent/Ports.tsx`), mapped onto
//! the existing hunter/port state and actions.

use std::fmt::Write as _;
use std::sync::Arc;

use crate::painter::{Rect, TextAlign};
use crate::themes::shared::kit::{self, BASE, BASE_SEMI, Icon, SMALL, tr};
use crate::themes::shared::tokens::RADIUS_XL;
use crate::{ContextTarget, FocusedInput, HunterMode, PortKey, RClickRegion, UiAction, VeltUi};
use velt_core::PortProtocol;
use velt_state::{AppState, PortStateFilter};

/// ASCII case-insensitive substring test (Unicode fallback for non-ASCII needles).
fn contains_needle(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let hb = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.len() > hb.len() {
        return false;
    }
    for s in 0..=hb.len() - nb.len() {
        let mut ok = true;
        for k in 0..nb.len() {
            if !hb[s + k].eq_ignore_ascii_case(&nb[k]) {
                ok = false;
                break;
            }
        }
        if ok {
            return true;
        }
    }
    false
}

/// Formats an ASCII-lowercased copy of `raw` into `buf`; returns false when the
/// text contains non-ASCII (caller falls back to Unicode lowercasing).
fn lower_ascii_into(raw: &str, buf: &mut kit::StackFmt<64>) -> bool {
    buf.clear();
    for ch in raw.chars() {
        if !ch.is_ascii() {
            return false;
        }
        let l = ch.to_ascii_lowercase();
        let _ = write!(buf, "{l}");
    }
    true
}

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
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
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
    let right = area.x + area.w - 24.0;
    let by = area.y + 16.0;
    let export_r = Rect::new(right - w_export, by, w_export, 32.0);
    let flush_r = Rect::new(export_r.x - 4.0 - w_flush, by, w_flush, 32.0);
    let group_r = Rect::new(flush_r.x - 4.0 - w_group, by, w_group, 32.0);
    let content_y = kit::page_header(ui, area, tr("占用与端口", "Locks & ports"), None, 32.0);

    if is_ports {
        if group_r.x > area.x + 220.0 {
            if ui.port_group_by_app {
                ui.painter.fill_rounded_rect(group_r, 4.0, &t.subtle);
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
        }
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
    kit::selector_tabs(ui, area.x + 20.0, bar_y, &tabs, selected, |i| {
        UiAction::SetHunterMode(if i == 0 {
            HunterMode::Port
        } else {
            HunterMode::File
        })
    });

    if is_ports {
        let scope_labels = [
            tr("全部范围", "Any exposure"),
            tr("对外开放", "Open to network"),
            tr("仅本机", "This PC only"),
        ];
        let proto_labels = [tr("全部协议", "Any protocol"), "TCP", "UDP"];
        let scope = ui.fluent.ports_scope.min(2) as usize;
        let proto = ui.fluent.ports_proto.min(2) as usize;
        let search_w = 220.0_f32.min((area.w * 0.32).max(120.0));
        let search_r = Rect::new(
            area.x + area.w - 24.0 - search_w,
            bar_y + 4.0,
            search_w,
            32.0,
        );
        let proto_r = Rect::new(search_r.x - 8.0 - 128.0, bar_y + 4.0, 128.0, 32.0);
        let scope_r = Rect::new(proto_r.x - 8.0 - 148.0, bar_y + 4.0, 148.0, 32.0);
        let state_filter = ui.port_state_filter;
        let state_lbl = match state_filter {
            PortStateFilter::All => tr("全部状态", "Any state"),
            PortStateFilter::Listening => "LISTENING",
            PortStateFilter::Bound => "BOUND",
        };
        let next_state = match state_filter {
            PortStateFilter::All => PortStateFilter::Listening,
            PortStateFilter::Listening => PortStateFilter::Bound,
            PortStateFilter::Bound => PortStateFilter::All,
        };
        let state_r = Rect::new(scope_r.x - 8.0 - 124.0, bar_y + 4.0, 124.0, 32.0);
        if scope_r.x > area.x + 360.0 {
            cycle_dropdown(
                ui,
                scope_r,
                scope_labels[scope],
                UiAction::FluentPortsScope(((scope + 1) % 3) as u8),
            );
            cycle_dropdown(
                ui,
                proto_r,
                proto_labels[proto],
                UiAction::FluentPortsProto(((proto + 1) % 3) as u8),
            );
            if state_r.x > area.x + 250.0 {
                cycle_dropdown(
                    ui,
                    state_r,
                    state_lbl,
                    UiAction::SetPortStateFilter(next_state),
                );
            }
        }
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
            let qy = content_y + 40.0;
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

        let list_top = content_y + 40.0 + quick_h;
        let list_r = Rect::new(
            area.x + 24.0,
            list_top,
            (area.w - 48.0).max(80.0),
            (area.y + area.h - 16.0 - list_top).max(40.0),
        );
        let mut indices = std::mem::take(&mut ui.fluent.port_indices);
        indices.clear();
        let mut qbuf = kit::StackFmt::<64>::new();
        let raw_query = ui.hunter_port_input.trim();
        let ascii_lower = lower_ascii_into(raw_query, &mut qbuf);
        let unicode_lower: Option<String> = if ascii_lower {
            None
        } else {
            Some(velt_core::to_lowercase_unicode(raw_query))
        };
        let needle = match &unicode_lower {
            Some(s) => s.trim_start_matches(':'),
            None => qbuf.as_str().trim_start_matches(':'),
        };
        let mut free_port = false;
        if let Ok(n) = needle.parse::<u32>()
            && (1..65536).contains(&n)
            && !needle.is_empty()
        {
            free_port = state.latest.as_ref().is_none_or(|s| {
                !s.ports
                    .iter()
                    .any(|p| p.local_port as u32 == n && p.state == "LISTENING")
            });
        }
        if let Some(snap) = &state.latest {
            for (i, p) in snap.ports.iter().enumerate() {
                let lan = p.local_addr == "0.0.0.0" || p.local_addr == "::";
                if (scope == 1 && !lan) || (scope == 2 && lan) {
                    continue;
                }
                match proto {
                    1 if p.protocol != PortProtocol::Tcp => continue,
                    2 if p.protocol != PortProtocol::Udp => continue,
                    _ => {}
                }
                if !ui.port_state_filter.matches(p) {
                    continue;
                }
                if !needle.is_empty() {
                    let mut pb = kit::StackFmt::<8>::new();
                    let _ = write!(pb, "{}", p.local_port);
                    if !contains_needle(pb.as_str(), needle)
                        && !contains_needle(&p.process_name, needle)
                        && !contains_needle(&p.local_addr, needle)
                    {
                        continue;
                    }
                }
                indices.push(i);
            }
        }
        let count = indices.len();
        let mut rows = std::mem::take(&mut ui.fluent.port_rows);
        rows.clear();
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
                let force_expand = !needle.is_empty();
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
                    let key = velt_core::to_lowercase_unicode(name);
                    let expanded = force_expand || ui.expanded_port_groups.contains(&key);
                    rows.push((true, indices[i], j - i, expanded));
                    if expanded {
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
        let info_h = if free_port { 40.0 + 8.0 } else { 0.0 };
        if free_port {
            let mut f = kit::StackFmt::<64>::new();
            if is_en {
                let _ = write!(f, "Port {needle} is free to use.");
            } else {
                let _ = write!(f, "端口 {needle} 空闲，可以使用。");
            }
            kit::info_bar(
                ui,
                Rect::new(list_r.x, list_r.y, list_r.w, 40.0),
                f.as_str(),
                kit::InfoTone::Info,
            );
        }
        let viewport = Rect::new(
            list_r.x,
            list_r.y + info_h,
            list_r.w,
            (list_r.h - info_h).max(40.0),
        );
        let header_h = 40.0;
        let row_h = 44.0;
        let wide = viewport.w >= 860.0;
        let slim = viewport.w < 560.0;
        let content_h = header_h + row_count as f32 * row_h;
        let scroll = kit::begin_scroll(ui, viewport, content_h);
        let card_r = Rect::new(viewport.x, viewport.y, viewport.w, viewport.h);
        kit::card_fill(ui, card_r, RADIUS_XL);
        let _clip = ui.painter.push_clip(viewport);

        let port_w = 74.0;
        let proto_w = if slim { 0.0 } else { 70.0 };
        let addr_w = if wide { 150.0 } else { 0.0 };
        let expo_w = if slim { 0.0 } else { 110.0 };
        let pid_w = if wide { 76.0 } else { 0.0 };
        let act_w = if wide { 96.0 } else { 0.0 };
        let mut cx = viewport.x + 16.0;
        let port_x = cx;
        cx += port_w;
        let proto_x = cx;
        cx += proto_w;
        let addr_x = cx;
        cx += addr_w;
        let expo_x = cx;
        cx += expo_w;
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
            (port_x, port_w, tr("端口", "Port")),
            (proto_x, proto_w, tr("协议", "Protocol")),
            (addr_x, addr_w, tr("地址", "Address")),
            (expo_x, expo_w, tr("范围", "Exposure")),
            (app_x, app_w, tr("程序", "App")),
            (pid_x, pid_w, "PID"),
        ];
        for (x, w, label) in header_texts {
            if w > 0.0 {
                ui.painter.draw_text(
                    label,
                    Rect::new(x, head_r.y, w, header_h),
                    SMALL,
                    TextAlign::Left,
                    &t.text_2,
                );
            }
        }

        let first = ((scroll - header_h).max(0.0) / row_h).floor() as usize;
        let visible = (viewport.h / row_h).ceil() as usize + 2;
        for pos in first..(first + visible).min(row_count) {
            let Some(&(is_header, port_idx, group_count, group_open)) = rows.get(pos) else {
                continue;
            };
            let y = viewport.y + header_h + pos as f32 * row_h - scroll;
            let rr = Rect::new(viewport.x, y.round(), viewport.w, row_h);
            if rr.y + rr.h < viewport.y + header_h || rr.y > viewport.y + viewport.h {
                continue;
            }
            if is_header {
                if let Some(snap) = &state.latest {
                    let p = &snap.ports[port_idx];
                    let hov = kit::hovered(ui, rr);
                    if hov {
                        ui.painter.fill_rect(rr, &t.subtle);
                    }
                    kit::draw_icon(
                        ui,
                        if group_open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        Rect::new(rr.x + 12.0, rr.y + 15.0, 14.0, 14.0),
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
                    let key = velt_core::to_lowercase_unicode(&p.process_name);
                    ui.push_hit(rr, UiAction::TogglePortGroup(Arc::from(key.as_str())));
                }
                continue;
            }
            if let Some(snap) = &state.latest {
                let p = &snap.ports[port_idx];
                if kit::hovered(ui, rr) {
                    ui.painter.fill_rect(rr, &t.subtle);
                }
                let mut f = kit::StackFmt::<16>::new();
                let _ = write!(f, "{}", p.local_port);
                ui.painter.draw_text(
                    f.as_str(),
                    Rect::new(port_x, rr.y, port_w, row_h),
                    BASE,
                    TextAlign::Left,
                    &t.text_1,
                );
                if !slim {
                    ui.painter.draw_text(
                        match p.protocol {
                            PortProtocol::Tcp => "TCP",
                            PortProtocol::Udp => "UDP",
                        },
                        Rect::new(proto_x, rr.y, proto_w, row_h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
                if wide {
                    kit::draw_ellipsis(
                        ui,
                        &p.local_addr,
                        Rect::new(addr_x, rr.y, addr_w, row_h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
                if !slim {
                    let lan = p.local_addr == "0.0.0.0" || p.local_addr == "::";
                    kit::draw_icon(
                        ui,
                        if lan { Icon::Globe } else { Icon::Lock },
                        Rect::new(expo_x, rr.y + 14.0, 16.0, 16.0),
                        t.text_2,
                    );
                    ui.painter.draw_text(
                        if lan {
                            tr("对外开放", "Network")
                        } else {
                            tr("仅本机", "This PC")
                        },
                        Rect::new(expo_x + 22.0, rr.y, expo_w - 22.0, row_h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
                // App name + icon (click → locate process).
                let proc = snap.processes.iter().find(|q| q.pid == p.pid);
                if let Some(q) = proc {
                    ui.draw_process_icon(&q.exe_path, Rect::new(app_x, rr.y + 13.0, 18.0, 18.0));
                }
                let app_name_x = if proc.is_some() { app_x + 26.0 } else { app_x };
                kit::draw_ellipsis(
                    ui,
                    &p.process_name,
                    Rect::new(
                        app_name_x,
                        rr.y,
                        (app_w - (app_name_x - app_x)).max(40.0),
                        row_h,
                    ),
                    BASE,
                    TextAlign::Left,
                    &t.text_1,
                );
                if let Some(q) = proc {
                    let hit = Rect::new(app_x, rr.y, (app_w - 4.0).max(40.0), row_h);
                    if kit::hovered(ui, hit) {
                        ui.painter.draw_line(
                            hit.x,
                            hit.y + hit.h - 10.0,
                            hit.x
                                + ui.painter
                                    .measure_text_width(&p.process_name, BASE)
                                    .min(hit.w),
                            hit.y + hit.h - 10.0,
                            1.0,
                            &t.text_1,
                        );
                    }
                    ui.push_hit(hit, UiAction::OpenProInspectorPid(q.pid));
                    if wide {
                        let mut pf = kit::StackFmt::<16>::new();
                        let _ = write!(pf, "{}", p.pid);
                        ui.painter.draw_text(
                            pf.as_str(),
                            Rect::new(pid_x, rr.y, pid_w, row_h),
                            SMALL,
                            TextAlign::Left,
                            &t.text_2,
                        );
                        if q.pid > 4 {
                            let end_r = Rect::new(act_x, rr.y + 8.0, 84.0, 28.0);
                            kit::button(
                                ui,
                                end_r,
                                tr("结束程序", "End app"),
                                None,
                                kit::ButtonTone::Standard,
                                true,
                                true,
                                UiAction::EndProcessPid(q.pid, q.create_time),
                            );
                        }
                    }
                }
                let title_start = ui.context_titles.len();
                let _ = write!(ui.context_titles, ":{} · {}", p.local_port, p.process_name);
                let local_addr = if let Some(cached) = ui
                    .port_addr_cache
                    .iter()
                    .find(|addr| addr.as_ref() == p.local_addr.as_str())
                {
                    Arc::clone(cached)
                } else {
                    let addr: Arc<str> = Arc::from(p.local_addr.as_str());
                    ui.port_addr_cache.push(Arc::clone(&addr));
                    addr
                };
                ui.rclick_regions.push(RClickRegion {
                    rect: rr,
                    title: title_start..ui.context_titles.len(),
                    target: ContextTarget::HunterPort {
                        create_time: proc.filter(|q| q.pid > 4).map(|q| q.create_time),
                        key: PortKey {
                            protocol: p.protocol,
                            local_addr,
                            local_port: p.local_port,
                            pid: p.pid,
                        },
                        is_tcp: p.protocol == PortProtocol::Tcp,
                    },
                });
            }
        }
        if count == 0 {
            ui.painter.draw_text(
                tr("没有匹配的端口", "No matching ports"),
                Rect::new(viewport.x, viewport.y + 80.0, viewport.w, 24.0),
                BASE,
                TextAlign::Center,
                &t.text_2,
            );
        }
        ui.fluent.port_indices = indices;
        ui.fluent.port_rows = rows;
        ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
        return;
    }

    // ── File locks mode ─────────────────────────────────────────────────────
    let content_x = area.x + 24.0;
    let content_w = (area.w - 48.0).max(80.0);
    let mut y = content_y + 44.0;
    let btn_l = tr("检查占用", "Check locks");
    let pick_file = tr("选择文件", "Pick file");
    let pick_folder = tr("选择文件夹", "Pick folder");
    let run_w = kit::button_width(ui, btn_l, None, false);
    let pf_w = kit::button_width(ui, pick_file, None, false);
    let pdir_w = kit::button_width(ui, pick_folder, None, false);
    let run_r = Rect::new(content_x + content_w - run_w, y, run_w, 32.0);
    let pdir_r = Rect::new(run_r.x - 8.0 - pdir_w, y, pdir_w, 32.0);
    let pf_r = Rect::new(pdir_r.x - 8.0 - pf_w, y, pf_w, 32.0);
    let path_w = (pf_r.x - 12.0 - content_x).max(120.0);
    let path_r = Rect::new(content_x, y, path_w, 32.0);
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
        has_path,
        UiAction::RunHunterFileCheck,
    );
    y += 44.0;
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
    let list_r = Rect::new(
        content_x,
        y,
        content_w,
        (area.y + area.h - 16.0 - y).max(60.0),
    );
    let row_h = 48.0;
    let content_h = 44.0 + ui.hunter_lockers.len() as f32 * row_h;
    let scroll = kit::begin_scroll(ui, list_r, content_h);
    kit::card_fill(ui, list_r, RADIUS_XL);
    let _clip = ui.painter.push_clip(list_r);
    if ui.hunter_lockers.is_empty() {
        let msg = if ui.hunter_queried_path.is_some() {
            tr("没有程序占用这个路径", "No processes are locking this path")
        } else {
            tr(
                "选择文件或文件夹，检查谁正在占用它",
                "Pick a file or folder to see what is locking it",
            )
        };
        ui.painter.draw_text(
            msg,
            Rect::new(list_r.x, list_r.y + 48.0, list_r.w, 24.0),
            BASE,
            TextAlign::Center,
            &t.text_2,
        );
    } else {
        let first = ((scroll - 44.0).max(0.0) / row_h).floor() as usize;
        let visible = (list_r.h / row_h).ceil() as usize + 2;
        for i in first..(first + visible).min(ui.hunter_lockers.len()) {
            let row = &ui.hunter_lockers[i];
            let ry = list_r.y + 44.0 + i as f32 * row_h - scroll;
            let rr = Rect::new(list_r.x, ry.round(), list_r.w, row_h);
            if rr.y + rr.h < list_r.y + 40.0 || rr.y > list_r.y + list_r.h {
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
            let mut f = kit::StackFmt::<64>::new();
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
                Rect::new(rr.x + 16.0, rr.y + 25.0, (rr.w - 32.0).max(60.0), 16.0),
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
    }
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, area);
    let _ = Icon::Check;
}
