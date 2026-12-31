//! Shared Fluent / Neutral user sessions and their process tree.

use std::fmt::Write as _;

use crate::components::widgets;
use crate::painter::{FontStyle, Rect, SidebarIcon, TextAlign};
use crate::tabs::user_tree::{RowGeometry, TreeDimensions, layout_rows};
use crate::themes::shared::kit::{self, BASE, BASE_SEMI, Icon, NSM, SMALL, tr};
use crate::{
    ContextTarget, RClickRegion, SessionReadState, UiAction, UserFlatEntry, UserProcessActivity,
    VeltUi,
};
use velt_core::{SessionState, SystemSummary};
use velt_state::AppState;

const HEADER_H: f32 = 32.0;
const SESSION_H: f32 = 64.0;
const ROW_H: f32 = 36.0;
const FOOTER_H: f32 = 52.0;
const CARD_GAP: f32 = 8.0;

use crate::tabs::users::{UserMetric, UserMetrics, metric_columns};

#[derive(Clone, Copy)]
struct MetricLayout<'a> {
    cols: &'static [UserMetric],
    x: f32,
    width: f32,
    summary: Option<&'a SystemSummary>,
}

impl MetricLayout<'_> {
    fn draw(self, ui: &VeltUi, row: Rect, m: UserMetrics, fmt: &mut String) {
        let t = ui.theme;

        for (i, col) in self.cols.iter().enumerate() {
            let cell = Rect::new(self.x + i as f32 * self.width, row.y, self.width, row.h);
            let (text, quiet) = col.format_row(fmt, m, self.summary, ui.byte_unit);
            let load = match (col, self.summary) {
                (UserMetric::Cpu, Some(s)) if !quiet && !s.telemetry_pending && !s.cpu_pending => {
                    m.cpu / 100.0
                }
                (UserMetric::Mem, Some(s)) => m.mem as f32 / s.memory_total_bytes.max(1) as f32,
                _ => 0.0,
            };
            // Highlight the share of total CPU / memory without tinting every zero cell.
            if load > 0.001 && !t.high_contrast {
                let tint = if ui.is_neutral() { t.ink } else { t.accent };
                ui.painter.fill_rect(
                    Rect::new(cell.x + 2.0, cell.y + 1.0, cell.w - 4.0, cell.h - 2.0),
                    &kit::alpha(tint, load.min(1.0) * 0.12),
                );
            }
            ui.painter.draw_text(
                text,
                Rect::new(cell.x + 4.0, cell.y, cell.w - 20.0, cell.h),
                FontStyle::SmallMono,
                TextAlign::Right,
                &if quiet { t.text_2 } else { t.text_1 },
            );
        }
    }
}

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let t = ui.theme;
    ui.prepare_user_rows(state);
    let users = std::mem::take(&mut ui.cached_users);
    let flat = std::mem::take(&mut ui.users_flat_rows);

    let mut note = kit::StackFmt::<64>::new();
    match (kit::is_en(), users.len()) {
        (true, 1) => {
            let _ = write!(note, "1 session");
        }
        (true, n) => {
            let _ = write!(note, "{n} sessions");
        }
        (false, n) => {
            let _ = write!(note, "{n} 个会话");
        }
    }
    let content_y = kit::page_header(
        ui,
        area,
        tr("用户", "Users"),
        (ui.session_read_state == SessionReadState::Ready).then_some(note.as_str()),
        0.0,
    );
    let content_x = area.x + 24.0;
    let content_w = (area.w - 48.0).max(1.0);
    if ui.is_neutral() || ui.search_rect.w == 0.0 {
        let search_w = (content_w * 0.42).min(240.0);
        kit::text_box(
            ui,
            Rect::new(
                content_x + content_w - search_w,
                area.y + 16.0,
                search_w,
                34.0,
            ),
            &state.search_query,
            velt_core::i18n::strings().ui_nav.search_users_placeholder,
            crate::FocusedInput::Search,
            UiAction::FocusSearch,
            Some(UiAction::ClearSearch),
        );
    }
    let header_h = if users.is_empty() { 0.0 } else { HEADER_H };
    let viewport_y = content_y + header_h;
    let viewport = Rect::new(
        content_x,
        viewport_y,
        content_w,
        (area.y + area.h - 16.0 - viewport_y).max(0.0),
    );
    let scale = ui.painter.font_scale().max(1.0);
    let col_w = (104.0 * scale).ceil();
    let cols = metric_columns(content_w, col_w, 248.0);
    let layout = MetricLayout {
        cols,
        x: content_x + content_w - col_w * cols.len() as f32,
        width: col_w,
        summary: state.latest.as_ref().map(|s| &s.summary),
    };
    let child_h = (ROW_H * scale).ceil();
    let mut geometry = std::mem::take(&mut ui.users_row_geometry);
    let content_h = layout_rows(
        &mut geometry,
        &flat,
        &users,
        &ui.users_motion,
        ui.own_session_id,
        TreeDimensions {
            session: SESSION_H,
            process: child_h,
            footer: FOOTER_H,
            gap: CARD_GAP,
        },
    );
    let scroll = kit::begin_scroll(ui, viewport, content_h);

    if users.is_empty() {
        draw_empty(ui, state.search_query.trim().is_empty(), viewport);
        ui.cached_users = users;
        ui.users_flat_rows = flat;
        ui.users_row_geometry = geometry;
        return;
    }

    ui.painter.draw_text(
        tr("会话 / 进程", "Session / Process"),
        Rect::new(
            content_x + 16.0,
            content_y,
            (layout.x - content_x - 24.0).max(0.0),
            header_h,
        ),
        SMALL,
        TextAlign::Left,
        &t.text_2,
    );
    for (i, &col) in cols.iter().enumerate() {
        ui.painter.draw_text(
            col.label(layout.summary),
            Rect::new(
                layout.x + i as f32 * col_w,
                content_y,
                col_w - 16.0,
                header_h,
            ),
            SMALL,
            TextAlign::Right,
            &t.text_2,
        );
    }

    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let mut fmt = std::mem::take(&mut ui.fmt_buf);
    let _clip = ui.painter.push_clip(viewport);
    let origin_y = viewport.y - scroll;
    let visible_bottom = scroll + viewport.h;
    let mut next = 0;
    while let Some(UserFlatEntry::Session { idx, expanded }) = flat.get(next) {
        let u = &users[*idx];
        let g = geometry[next];
        let child_start = next + 1;
        next = child_start;
        while next < flat.len() && !matches!(flat[next], UserFlatEntry::Session { .. }) {
            next += 1;
        }
        let is_own = Some(u.session_id) == ui.own_session_id;
        let card = Rect::new(content_x, origin_y + g.top, content_w, g.bottom - g.top);
        if card.y >= viewport.y + viewport.h {
            break;
        }
        if card.y + card.h <= viewport.y {
            continue;
        }
        kit::card(ui, card);
        let session = Rect::new(card.x, card.y, card.w, SESSION_H);
        if session.y + session.h > viewport.y {
            if kit::hovered(ui, session) && viewport.contains(ui.hover_pos.0, ui.hover_pos.1) {
                ui.painter.fill_rounded_rect(
                    Rect::new(
                        session.x + 1.0,
                        session.y + 1.0,
                        session.w - 2.0,
                        session.h - 2.0,
                    ),
                    8.0,
                    &t.hover,
                );
            }
            kit::avatar(
                ui,
                Rect::new(session.x + 16.0, session.y + 16.0, 32.0, 32.0),
                &u.username,
                is_own,
            );
            let identity_x = session.x + 60.0;
            let menu_x = layout.x - 36.0;
            let ops_x = if is_own {
                layout.x - 32.0
            } else {
                menu_x - 24.0
            };
            let identity_w = (ops_x - identity_x - 8.0).max(0.0);
            kit::draw_ellipsis(
                ui,
                &u.username,
                Rect::new(identity_x, session.y + 10.0, identity_w, 24.0),
                BASE_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            let status = if is_own {
                tr("当前会话", "Current session")
            } else {
                match u.state {
                    SessionState::Active => tr("活动", "Active"),
                    SessionState::Connected => tr("已连接", "Connected"),
                    SessionState::Disconnected => tr("已断开", "Disconnected"),
                    SessionState::Idle => tr("空闲", "Idle"),
                    _ => tr("其他", "Other"),
                }
            };
            let mut meta = kit::StackFmt::<96>::new();
            if state.latest.is_none() {
                let _ = write!(meta, "{status} · #{}", u.session_id);
            } else if kit::is_en() {
                let unit = if u.process_count == 1 {
                    "process"
                } else {
                    "processes"
                };
                let _ = write!(
                    meta,
                    "{status} · {} {unit} · #{}",
                    u.process_count, u.session_id
                );
            } else {
                let _ = write!(
                    meta,
                    "{status} · {} 个进程 · #{}",
                    u.process_count, u.session_id
                );
            }
            kit::draw_ellipsis(
                ui,
                meta.as_str(),
                Rect::new(identity_x, session.y + 35.0, identity_w, 18.0),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
            widgets::draw_chevron_t(
                &ui.painter,
                Rect::new(ops_x, session.y + 24.0, 16.0, 16.0),
                g.chevron,
                t.text_2,
            );
            let title_start = ui.context_titles.len();
            if !u.domain.is_empty() {
                ui.context_titles.push_str(&u.domain);
                ui.context_titles.push('\\');
            }
            ui.context_titles.push_str(&u.username);
            ui.rclick_regions.push(RClickRegion {
                rect: session,
                title: title_start..ui.context_titles.len(),
                target: ContextTarget::UserSession {
                    session_id: u.session_id,
                },
            });
            ui.push_hit(session, UiAction::ToggleExpandSession(u.session_id));
            if !is_own {
                let menu = Rect::new(menu_x, session.y + (SESSION_H - 28.0) * 0.5, 28.0, 28.0);
                if ui.is_context_session(u.session_id) {
                    ui.painter.fill_rounded_rect(menu, 6.0, &t.track);
                }
                kit::icon_button(ui, menu, Icon::Dots, UiAction::OpenUserSessionMenu);
            }
            layout.draw(
                ui,
                session,
                UserMetrics {
                    cpu: u.cpu_percent,
                    mem: u.memory_bytes,
                    activity: UserProcessActivity {
                        disk: u.disk_bytes_per_sec,
                        net: u.net_bytes_per_sec,
                        net_status: u.net_status,
                        gpu_status: u.gpu_status,
                        gpu: u.gpu_percent,
                        rates_pending: u.all_rates_pending,
                    },
                },
                &mut fmt,
            );
        }

        let child_y = card.y + SESSION_H;
        if child_start != next && g.chevron > 0.0 {
            divider(ui, card, child_y);
        }
        for (entry, r) in flat[child_start..next]
            .iter()
            .zip(&geometry[child_start..next])
        {
            if !r.is_visible(scroll, visible_bottom) {
                continue;
            }
            let crop_y = r.visible_top.max(scroll);
            let crop_h = r.visible_bottom.min(visible_bottom) - crop_y;
            let crop = Rect::new(card.x, origin_y + crop_y, card.w, crop_h);
            let _row_clip = (r.branch.fraction < 1.0).then(|| ui.painter.push_clip(crop));
            let _opacity = ui.painter.push_opacity(crop, r.branch.opacity);
            let row = Rect::new(card.x, origin_y + r.top, card.w, child_h);
            draw_process_row(ui, viewport, row, entry, *r, layout, &mut fmt);
        }
        if let Some(footer) = g.footer {
            let branch = ui.users_motion.session(u.session_id, *expanded);
            let top = footer.max(scroll);
            let bottom = g.bottom.min(visible_bottom);
            if bottom > top && branch.opacity > 0.0 {
                let footer_y = origin_y + footer;
                let crop = Rect::new(card.x, origin_y + top, card.w, bottom - top);
                let _footer_clip = ui.painter.push_clip(crop);
                let _opacity = ui.painter.push_opacity(crop, branch.opacity);
                divider(ui, card, footer_y);
                draw_session_actions(
                    ui,
                    card,
                    footer_y,
                    u.session_id,
                    u.state,
                    branch.interactive,
                );
            }
        }
    }
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
    ui.cached_users = users;
    ui.users_flat_rows = flat;
    ui.users_row_geometry = geometry;
    ui.fmt_buf = fmt;
}

fn divider(ui: &VeltUi, card: Rect, y: f32) {
    ui.painter.draw_line(
        card.x + 1.0,
        y - 0.5,
        card.x + card.w - 1.0,
        y - 0.5,
        1.0,
        &ui.theme.border,
    );
}

fn draw_process_row(
    ui: &mut VeltUi,
    viewport: Rect,
    row: Rect,
    entry: &UserFlatEntry,
    geometry: RowGeometry,
    layout: MetricLayout<'_>,
    fmt: &mut String,
) {
    let t = ui.theme;
    let (name, icon, cpu, mem, activity, count, in_group, action) = match entry {
        UserFlatEntry::ProcessGroup {
            session_id,
            group_key,
            name,
            icon_exe_path,
            count,
            cpu_percent,
            memory_bytes,
            activity,
            ..
        } => (
            name,
            icon_exe_path,
            *cpu_percent,
            *memory_bytes,
            *activity,
            Some(*count),
            false,
            UiAction::ToggleExpandUserGroup(*session_id, group_key.clone()),
        ),
        UserFlatEntry::Process {
            pid,
            name,
            icon_exe_path,
            cpu_percent,
            memory_bytes,
            activity,
            in_group,
        } => (
            name,
            icon_exe_path,
            *cpu_percent,
            *memory_bytes,
            *activity,
            None,
            *in_group,
            UiAction::OpenProInspectorPid(*pid),
        ),
        UserFlatEntry::Session { .. } => return,
    };
    let pid = match action {
        UiAction::OpenProInspectorPid(pid) => Some(pid),
        _ => None,
    };
    let hovered = geometry.branch.interactive
        && kit::hovered(ui, row)
        && viewport.contains(ui.hover_pos.0, ui.hover_pos.1);
    if hovered {
        ui.painter.fill_rounded_rect(
            Rect::new(row.x + 4.0, row.y + 1.0, row.w - 8.0, row.h - 2.0),
            6.0,
            &t.hover,
        );
    }
    let center = row.y + row.h * 0.5;
    if count.is_some() {
        widgets::draw_chevron_t(
            &ui.painter,
            Rect::new(row.x + 48.0, center - 7.0, 14.0, 14.0),
            geometry.chevron,
            t.text_2,
        );
    }
    let indent = if in_group { 24.0 } else { 0.0 };
    let icon_x = row.x + 68.0 + indent;
    if in_group {
        ui.painter
            .draw_line(icon_x - 16.0, center, icon_x - 6.0, center, 1.0, &t.border);
    }
    ui.draw_process_icon(icon, Rect::new(icon_x, center - 8.0, 16.0, 16.0));
    let name_x = icon_x + 24.0;
    let label_w = (layout.x - name_x - 12.0).max(0.0);
    let style = if ui.is_neutral() { NSM } else { BASE };
    let mut badge = kit::StackFmt::<24>::new();
    let mut name_w = label_w;
    if let Some(pid) = pid {
        // Children in a group can share the exact same name. Keep the PID
        // visible even when the executable name needs to be abbreviated.
        let _ = write!(badge, "PID {pid}");
        let pid_w = ui
            .painter
            .measure_text_width(badge.as_str(), FontStyle::SmallMono)
            .ceil()
            + 2.0;
        if label_w >= pid_w + 60.0 {
            let natural = ui.painter.measure_text_width(name, style).ceil() + 2.0;
            name_w = natural.min(label_w - pid_w - 8.0);
            ui.painter.draw_text(
                badge.as_str(),
                Rect::new(name_x + name_w + 8.0, row.y, pid_w, row.h),
                FontStyle::SmallMono,
                TextAlign::Left,
                &t.text_2,
            );
        }
    }
    if let Some(count) = count {
        let _ = write!(badge, "{count}");
        let badge_w = (ui
            .painter
            .measure_text_width(badge.as_str(), FontStyle::SmallMono)
            .ceil()
            + 12.0)
            .max(24.0);
        let badge_h = (18.0 * ui.painter.font_scale().max(1.0)).ceil();
        if label_w >= badge_w + 28.0 {
            let natural = ui.painter.measure_text_width(name, style).ceil() + 2.0;
            name_w = natural.min(label_w - badge_w - 8.0);
            let badge_r = Rect::new(
                name_x + name_w + 8.0,
                center - badge_h * 0.5,
                badge_w,
                badge_h,
            );
            ui.painter.fill_rounded_rect(badge_r, 6.0, &t.subtle);
            ui.painter.draw_text(
                badge.as_str(),
                badge_r,
                FontStyle::SmallMono,
                TextAlign::Center,
                &t.text_2,
            );
        }
    }
    kit::draw_ellipsis(
        ui,
        name,
        Rect::new(name_x, row.y, name_w, row.h),
        style,
        TextAlign::Left,
        &if in_group { t.text_2 } else { t.text_1 },
    );
    layout.draw(ui, row, UserMetrics { cpu, mem, activity }, fmt);
    if geometry.branch.interactive {
        ui.push_hit(row, action);
    }
}

fn draw_session_actions(
    ui: &mut VeltUi,
    card: Rect,
    y: f32,
    id: u32,
    state: SessionState,
    interactive: bool,
) {
    let logoff = tr("注销", "Sign out");
    let disconnect = tr("断开连接", "Disconnect");
    let verified = ui.user_session_can_manage(id);
    let logoff_w = kit::button_width(ui, logoff, None, false);
    let disconnect_w = kit::button_width(ui, disconnect, None, false);
    let logoff_r = Rect::new(card.x + card.w - 16.0 - logoff_w, y + 10.0, logoff_w, 32.0);
    let disconnect_r = Rect::new(
        logoff_r.x - 8.0 - disconnect_w,
        y + 10.0,
        disconnect_w,
        32.0,
    );
    let hits_start = ui.hit_regions.len();
    kit::button(
        ui,
        disconnect_r,
        disconnect,
        None,
        kit::ButtonTone::Standard,
        false,
        verified && state != SessionState::Disconnected,
        UiAction::DisconnectSession(id),
    );
    kit::button(
        ui,
        logoff_r,
        logoff,
        None,
        kit::ButtonTone::Standard,
        false,
        verified,
        UiAction::RequestLogoffSession(id),
    );
    if !interactive {
        ui.hit_regions.truncate(hits_start);
    }
}

fn draw_empty(ui: &VeltUi, no_query: bool, viewport: Rect) {
    let t = ui.theme;
    let _clip = ui.painter.push_clip(viewport);
    let body = Rect::new(
        viewport.x,
        viewport.y + ((viewport.h - 108.0) * 0.35).max(8.0),
        viewport.w,
        108.0,
    );
    kit::draw_icon(
        ui,
        Icon::Sidebar(SidebarIcon::Users),
        Rect::new(body.x + (body.w - 24.0) * 0.5, body.y, 24.0, 24.0),
        t.text_2,
    );
    let s = &velt_core::i18n::strings().ui_users;
    let (title, help) = match ui.session_read_state {
        SessionReadState::Loading => (s.loading_sessions, ""),
        SessionReadState::Failed => (s.session_read_failed, s.session_read_retry),
        SessionReadState::Ready if no_query => (
            tr("暂无用户会话", "No user sessions to show"),
            tr(
                "本机的登录会话会显示在这里。",
                "Sign-ins on this PC will appear here.",
            ),
        ),
        SessionReadState::Ready => (
            tr("没有匹配的会话", "No matching sessions"),
            tr(
                "试试其他用户名或会话编号。",
                "Try another user name or session ID.",
            ),
        ),
    };
    ui.painter.draw_text(
        title,
        Rect::new(body.x, body.y + 32.0, body.w, 28.0),
        BASE_SEMI,
        TextAlign::Center,
        &t.text_1,
    );
    kit::draw_ellipsis(
        ui,
        help,
        Rect::new(body.x, body.y + 60.0, body.w, 24.0),
        SMALL,
        TextAlign::Center,
        &t.text_2,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_metric_columns_preserve_the_name_column_at_each_breakpoint() {
        for col_w in [104.0, 115.0] {
            for (w, num) in [(380.0, 1), (590.0, 2), (932.0, 5)] {
                let cols = metric_columns(w, col_w, 248.0);
                assert_eq!(cols.len(), num);
                assert!(cols.contains(&UserMetric::Mem));
                assert!(w - cols.len() as f32 * col_w >= 248.0);
            }
        }
    }
}
