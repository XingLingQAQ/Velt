//! Fluent / Neutral "Users" page (prototype `fluent/Users.tsx`).

use std::fmt::Write as _;

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::painter::{Rect, TextAlign};
use crate::themes::shared::kit::{self, BASE, BASE_SEMI, Icon, SMALL, tr};
use crate::themes::shared::tokens::RADIUS_XL;
use crate::{
    ContextTarget, RClickRegion, UiAction, UserFlatEntry, VeltUi, format_mem_unit_into,
    format_rate_unit_into,
};
use velt_core::SessionState;
use velt_state::AppState;

const ROW_H: f32 = 68.0; // h-17
const APP_ROW_H: f32 = 36.0; // h-9
const FOOTER_H: f32 = 52.0;
const COL_W: f32 = 104.0; // 6.5rem

#[derive(Clone, Copy)]
enum Col {
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
}

fn columns_for(w: f32) -> ([Col; 5], usize) {
    let mut out = [Col::Mem; 5];
    let n = if w < 720.0 {
        out[0] = Col::Mem;
        1
    } else if w < 1080.0 {
        out[0] = Col::Cpu;
        out[1] = Col::Mem;
        2
    } else {
        out[0] = Col::Cpu;
        out[1] = Col::Mem;
        out[2] = Col::Disk;
        out[3] = Col::Net;
        out[4] = Col::Gpu;
        5
    };
    (out, n)
}

fn col_label(c: Col) -> &'static str {
    match c {
        Col::Cpu => "CPU",
        Col::Mem => tr("内存", "Memory"),
        Col::Disk => tr("磁盘", "Disk"),
        Col::Net => tr("网络", "Network"),
        Col::Gpu => "GPU",
    }
}

#[derive(Clone, Copy, Default)]
struct SessionMetrics {
    cpu: f32,
    mem: u64,
    disk: u64,
    net: u64,
    gpu: f32,
}

fn session_metrics(state: &AppState, session_id: u32) -> SessionMetrics {
    let mut out = SessionMetrics::default();
    if let Some(snap) = &state.latest {
        for p in &snap.processes {
            if p.session_id != session_id {
                continue;
            }
            out.cpu += p.cpu_percent;
            out.mem = out.mem.saturating_add(p.private_working_set);
            out.disk = out.disk.saturating_add(p.disk_bytes_per_sec);
            out.net = out.net.saturating_add(p.net_bps);
            out.gpu += p.gpu_percent;
        }
    }
    out
}

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let t = ui.theme;

    let first_build = ui.user_cache_key.is_none();
    if !ui.user_cache_key.as_ref().is_some_and(|k| {
        (k.0, k.1, k.2.as_str())
            == (
                state.view_rev,
                ui.sessions.len(),
                state.search_query.as_str(),
            )
    }) {
        let ukey = (
            state.view_rev,
            ui.sessions.len(),
            state.search_query.clone(),
        );
        ui.cached_users = state.aggregate_user_sessions(&ui.sessions);
        // Auto-expand the first active session only on the first render of a
        // visit — never on later live samples, otherwise collapsing the last
        // expanded card would immediately spring back open.
        if first_build
            && ui.expanded_sessions.is_empty()
            && let Some(first) = ui
                .cached_users
                .iter()
                .find(|u| u.state == SessionState::Active)
                .or_else(|| ui.cached_users.first())
        {
            ui.expanded_sessions.insert(first.session_id);
        }
        ui.user_cache_key = Some(ukey);
        ui.users_flat_key = None;
    }
    let flat_key = (
        state.view_rev,
        ui.sessions.len(),
        ui.users_expanded_rev,
        state.search_query.clone(),
    );
    if ui.users_flat_key.as_ref() != Some(&flat_key) {
        ui.users_flat_rows = crate::tabs::users::build_users_flat_rows(
            &ui.cached_users,
            &ui.expanded_sessions,
            &ui.expanded_user_groups,
            state,
        );
        ui.users_flat_key = Some(flat_key);
    }
    let users = std::mem::take(&mut ui.cached_users);
    let flat = std::mem::take(&mut ui.users_flat_rows);

    let mut f = kit::StackFmt::<64>::new();
    if kit::is_en() {
        let _ = write!(f, "{} sessions", users.len());
    } else {
        let _ = write!(f, "{} 个会话", users.len());
    }
    let content_y = kit::page_header(ui, area, tr("用户", "Users"), Some(f.as_str()), 0.0);
    let content_x = area.x + 24.0;
    let content_w = (area.w - 48.0).max(80.0);
    let viewport = Rect::new(
        content_x,
        content_y,
        content_w,
        (area.y + area.h - 16.0 - content_y).max(40.0),
    );

    let (cols, col_count) = columns_for(ui.width);
    let metrics_w = COL_W * col_count as f32;
    let metrics_x = content_x + content_w - metrics_w;
    let ops_x = metrics_x - 34.0;

    let mut content_h = 32.0_f32;
    let mut fi = 0usize;
    while fi < flat.len() {
        if let UserFlatEntry::Session { idx, expanded } = flat[fi] {
            let mut h = ROW_H;
            fi += 1;
            while fi < flat.len() && !matches!(flat[fi], UserFlatEntry::Session { .. }) {
                h += APP_ROW_H;
                fi += 1;
            }
            if expanded && users[idx].state != SessionState::Active {
                h += FOOTER_H;
            }
            content_h += h + 4.0;
        } else {
            fi += 1;
        }
    }
    let scroll = kit::begin_scroll(ui, viewport, content_h + 8.0);
    let fmt_buf = std::mem::take(&mut ui.fmt_buf);
    let mut fmt_buf = fmt_buf;
    let _clip = ui.painter.push_clip(viewport);

    // Column headers (right aligned metric names).
    ui.painter.draw_text(
        tr("用户", "User"),
        Rect::new(
            content_x + 16.0,
            viewport.y,
            (metrics_x - content_x - 24.0).max(60.0),
            32.0,
        ),
        SMALL,
        TextAlign::Left,
        &t.text_2,
    );
    for (c, &col) in cols.iter().enumerate().take(col_count) {
        let cx = metrics_x + c as f32 * COL_W;
        ui.painter.draw_text(
            col_label(col),
            Rect::new(cx, viewport.y, COL_W - 12.0, 32.0),
            SMALL,
            TextAlign::Right,
            &t.text_2,
        );
    }

    let mut y = viewport.y + 32.0 - scroll;
    let mem_total = state
        .latest
        .as_ref()
        .map_or(1, |s| s.summary.memory_total_bytes.max(1));
    let mut fi = 0usize;
    while fi < flat.len() {
        let UserFlatEntry::Session { idx, expanded } = flat[fi] else {
            fi += 1;
            continue;
        };
        let child_start = fi + 1;
        let mut child_end = child_start;
        while child_end < flat.len() && !matches!(flat[child_end], UserFlatEntry::Session { .. }) {
            child_end += 1;
        }
        fi = child_end;
        let u = &users[idx];
        let mut h = ROW_H;
        if expanded {
            h += (child_end - child_start) as f32 * APP_ROW_H;
            if u.state != SessionState::Active {
                h += FOOTER_H;
            }
        }
        let card_r = Rect::new(content_x, y.round(), content_w, h);
        if card_r.y + card_r.h < viewport.y - 2.0 || card_r.y > viewport.y + viewport.h + 2.0 {
            y += h + 4.0;
            continue;
        }
        let _card_clip = ui.painter.push_clip(card_r);
        kit::card(ui, card_r);
        let title_start = ui.context_titles.len();
        let _ = write!(ui.context_titles, "{}", u.username);
        let title_end = ui.context_titles.len();
        ui.rclick_regions.push(RClickRegion {
            rect: Rect::new(card_r.x, card_r.y, card_r.w, ROW_H),
            title: title_start..title_end,
            target: ContextTarget::UserSession {
                session_id: u.session_id,
            },
        });
        let row_r = Rect::new(card_r.x, card_r.y, card_r.w, ROW_H);
        if kit::hovered(ui, row_r) {
            ui.painter.fill_rounded_rect(
                Rect::new(row_r.x + 1.0, row_r.y + 1.0, row_r.w - 2.0, row_r.h - 2.0),
                RADIUS_XL,
                &t.subtle,
            );
        }
        let active = u.state == SessionState::Active;
        kit::avatar(
            ui,
            Rect::new(card_r.x + 16.0, card_r.y + 18.0, 32.0, 32.0),
            &u.username,
            active,
        );
        let name_w = (ops_x - card_r.x - 72.0).max(80.0);
        let mut name_buf = kit::StackFmt::<96>::new();
        let _ = write!(name_buf, "{} ({})", u.username, u.process_count);
        kit::draw_ellipsis(
            ui,
            name_buf.as_str(),
            Rect::new(card_r.x + 60.0, card_r.y + 13.0, name_w - 20.0, 22.0),
            BASE,
            TextAlign::Left,
            &t.text_1,
        );
        let state_label = match u.state {
            SessionState::Active => tr("活动会话", "Active session"),
            SessionState::Connected => tr("已连接", "Connected"),
            SessionState::Disconnected => tr("已断开", "Disconnected"),
            _ => tr("其他会话", "Other session"),
        };
        let mut sub_buf = kit::StackFmt::<64>::new();
        let _ = write!(sub_buf, "{} · #{}", state_label, u.session_id);
        kit::draw_ellipsis(
            ui,
            sub_buf.as_str(),
            Rect::new(card_r.x + 60.0, card_r.y + 35.0, name_w - 20.0, 18.0),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        kit::draw_icon(
            ui,
            if expanded {
                Icon::ChevronUp
            } else {
                Icon::ChevronDown
            },
            Rect::new(ops_x, card_r.y + 24.0, 16.0, 20.0),
            t.text_2,
        );
        ui.push_hit(row_r, UiAction::ToggleExpandSession(u.session_id));

        // Header metric cells: CPU / Memory / Disk / Network / GPU.
        let sm = session_metrics(state, u.session_id);
        let mut tmp = kit::StackFmt::<24>::new();
        for (c, &col) in cols.iter().enumerate().take(col_count) {
            let cell = Rect::new(metrics_x + c as f32 * COL_W, card_r.y, COL_W, ROW_H);
            let (load, color) = match col {
                Col::Cpu => {
                    tmp.clear();
                    let _ = write!(tmp, "{:.1}%", sm.cpu);
                    (sm.cpu / 100.0, t.text_1)
                }
                Col::Mem => {
                    let txt = format_mem_unit_into(&mut fmt_buf, sm.mem, ui.byte_unit);
                    tmp.clear();
                    let _ = write!(tmp, "{txt}");
                    (sm.mem as f32 / mem_total as f32, t.text_1)
                }
                Col::Disk => {
                    let txt = format_rate_unit_into(&mut fmt_buf, sm.disk, ui.byte_unit);
                    tmp.clear();
                    let _ = write!(tmp, "{txt}");
                    (sm.disk as f32 / (8.0 * 1024.0 * 1024.0), t.text_2)
                }
                Col::Net => {
                    let txt = format_rate_unit_into(&mut fmt_buf, sm.net, ui.byte_unit);
                    tmp.clear();
                    let _ = write!(tmp, "{txt}");
                    (sm.net as f32 / (6.0 * 1024.0 * 1024.0), t.text_2)
                }
                Col::Gpu => {
                    tmp.clear();
                    let _ = write!(tmp, "{:.1}%", sm.gpu);
                    (sm.gpu / 100.0, t.text_2)
                }
            };
            heat_cell(ui, cell, load, tmp.as_str(), &color);
        }

        // Expanded contents: same-name process groups (collapsible) and children.
        if expanded {
            let border_y = card_r.y + ROW_H - 0.5;
            ui.painter.draw_line(
                card_r.x + 1.0,
                border_y,
                card_r.x + card_r.w - 1.0,
                border_y,
                1.0,
                &t.border,
            );
            let mut row_y = card_r.y + ROW_H;
            for entry in &flat[child_start..child_end] {
                let ar = Rect::new(card_r.x, row_y, card_r.w, APP_ROW_H);
                let is_group = matches!(entry, UserFlatEntry::ProcessGroup { .. });
                if kit::hovered(ui, ar) || is_group {
                    ui.painter.fill_rect(ar, &t.subtle);
                }
                let (icon_path, display, cpu, mem, name_color, icon_x, name_x) = match entry {
                    UserFlatEntry::ProcessGroup {
                        name,
                        count,
                        expanded: group_open,
                        cpu_percent,
                        memory_bytes,
                        session_id,
                        group_key,
                        ..
                    } => {
                        let mut nb = kit::StackFmt::<128>::new();
                        let _ = write!(nb, "{name} ({count})");
                        kit::draw_icon(
                            ui,
                            if *group_open {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            },
                            Rect::new(card_r.x + 58.0, ar.y + 11.0, 14.0, 14.0),
                            t.text_2,
                        );
                        ui.push_hit(
                            ar,
                            UiAction::ToggleExpandUserGroup(*session_id, group_key.clone()),
                        );
                        // Name is drawn below from a temporary via direct call.
                        kit::draw_ellipsis(
                            ui,
                            nb.as_str(),
                            Rect::new(
                                card_r.x + 104.0,
                                ar.y,
                                (ops_x - card_r.x - 112.0).max(60.0),
                                APP_ROW_H,
                            ),
                            BASE_SEMI,
                            TextAlign::Left,
                            &t.text_1,
                        );
                        draw_user_metric_cells(
                            ui,
                            cols,
                            col_count,
                            metrics_x,
                            ar.y,
                            APP_ROW_H,
                            *cpu_percent,
                            *memory_bytes,
                            mem_total,
                            &mut fmt_buf,
                            &mut tmp,
                        );
                        row_y += APP_ROW_H;
                        continue;
                    }
                    UserFlatEntry::Process {
                        name,
                        icon_exe_path,
                        cpu_percent,
                        memory_bytes,
                        in_group,
                        ..
                    } => (
                        icon_exe_path.as_ref(),
                        name.as_str(),
                        *cpu_percent,
                        *memory_bytes,
                        if *in_group { t.text_2 } else { t.text_1 },
                        if *in_group { 84.0 } else { 62.0 },
                        if *in_group { 112.0 } else { 90.0 },
                    ),
                    UserFlatEntry::Session { .. } => continue,
                };
                ui.draw_process_icon(
                    icon_path,
                    Rect::new(card_r.x + icon_x, ar.y + 10.0, 16.0, 16.0),
                );
                kit::draw_ellipsis(
                    ui,
                    display,
                    Rect::new(
                        card_r.x + name_x,
                        ar.y,
                        (ops_x - card_r.x - name_x - 8.0).max(60.0),
                        APP_ROW_H,
                    ),
                    BASE,
                    TextAlign::Left,
                    &name_color,
                );
                draw_user_metric_cells(
                    ui,
                    cols,
                    col_count,
                    metrics_x,
                    ar.y,
                    APP_ROW_H,
                    cpu,
                    mem,
                    mem_total,
                    &mut fmt_buf,
                    &mut tmp,
                );
                if let UserFlatEntry::Process { pid, .. } = entry {
                    ui.push_hit(ar, UiAction::OpenProInspectorPid(*pid));
                }
                row_y += APP_ROW_H;
            }
            if u.state != SessionState::Active {
                let footer_y = card_r.y + h - FOOTER_H;
                ui.painter.draw_line(
                    card_r.x + 1.0,
                    footer_y,
                    card_r.x + card_r.w - 1.0,
                    footer_y,
                    1.0,
                    &t.border,
                );
                let logoff_w = kit::button_width(ui, tr("注销", "Sign out"), None, false);
                let disc_w = kit::button_width(ui, tr("断开连接", "Disconnect"), None, false);
                let logoff_r = Rect::new(
                    card_r.x + card_r.w - 12.0 - logoff_w,
                    footer_y + 10.0,
                    logoff_w,
                    32.0,
                );
                let disc_r = Rect::new(logoff_r.x - 8.0 - disc_w, footer_y + 10.0, disc_w, 32.0);
                kit::button(
                    ui,
                    disc_r,
                    tr("断开连接", "Disconnect"),
                    None,
                    kit::ButtonTone::Standard,
                    false,
                    u.state != SessionState::Disconnected,
                    UiAction::DisconnectSession(u.session_id),
                );
                kit::button(
                    ui,
                    logoff_r,
                    tr("注销", "Sign out"),
                    None,
                    kit::ButtonTone::Standard,
                    false,
                    true,
                    UiAction::RequestLogoffSession(u.session_id),
                );
            }
        }
        y += h + 4.0;
    }
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
    ui.cached_users = users;
    ui.users_flat_rows = flat;
    ui.fmt_buf = fmt_buf;
}

#[allow(clippy::too_many_arguments)]
fn draw_user_metric_cells(
    ui: &mut VeltUi,
    cols: [Col; 5],
    col_count: usize,
    metrics_x: f32,
    y: f32,
    row_h: f32,
    cpu: f32,
    mem: u64,
    mem_total: u64,
    fmt_buf: &mut String,
    tmp: &mut kit::StackFmt<24>,
) {
    let t = ui.theme;
    for (c, &col) in cols.iter().enumerate().take(col_count) {
        let cell = Rect::new(metrics_x + c as f32 * COL_W, y, COL_W, row_h);
        let (load, color) = match col {
            Col::Cpu => {
                tmp.clear();
                let _ = write!(tmp, "{cpu:.1}%");
                (cpu / 100.0, t.text_1)
            }
            Col::Mem => {
                let txt = format_mem_unit_into(fmt_buf, mem, ui.byte_unit);
                tmp.clear();
                let _ = write!(tmp, "{txt}");
                (mem as f32 / mem_total.max(1) as f32, t.text_1)
            }
            _ => {
                tmp.clear();
                let _ = write!(tmp, "—");
                (0.0, t.text_2)
            }
        };
        heat_cell(ui, cell, load, tmp.as_str(), &color);
    }
}

fn heat_cell(ui: &mut VeltUi, r: Rect, load: f32, text: &str, color: &D2D1_COLOR_F) {
    let t = ui.theme;
    let load = load.clamp(0.0, 1.0);
    if ui.is_neutral() {
        // neutral.css `.fx-heat`: no left divider, ink tint = l * 13%.
        if load > 0.001 {
            ui.painter.fill_rect(r, &kit::alpha(t.ink, load * 0.13));
        }
        ui.painter.draw_text(
            text,
            Rect::new(r.x + 4.0, r.y, r.w - 16.0, r.h),
            SMALL,
            TextAlign::Right,
            &t.text_1,
        );
        return;
    }
    let a = 0.04 + load * 0.34;
    if a > 0.041 {
        ui.painter.fill_rect(r, &kit::alpha(t.accent, a));
    }
    ui.painter
        .draw_line(r.x, r.y, r.x, r.y + r.h, 1.0, &t.border);
    ui.painter.draw_text(
        text,
        Rect::new(r.x + 4.0, r.y, r.w - 16.0, r.h),
        SMALL,
        TextAlign::Right,
        color,
    );
}
