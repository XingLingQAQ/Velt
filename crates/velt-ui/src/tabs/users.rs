//! User sessions tab with expandable per-session process breakdown.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::Arc;

use super::user_tree::{TreeDimensions, UserTreeMotion, layout_rows};
use crate::components::widgets;
use crate::painter::{FontStyle, Rect, TextAlign};
use crate::theme::ThemeMode;
use crate::*;
use velt_core::{SessionState, SystemSummary};
use velt_state::{AppState, UserSessionRow};

fn split_num_unit(s: &str) -> (&str, &str) {
    let bytes = s.as_bytes();
    let mut end = 0usize;
    let mut has_digit = false;
    while end < bytes.len() {
        let b = bytes[end];
        if b.is_ascii_digit() {
            has_digit = true;
            end += 1;
        } else if (b == b'.' || b == b',') && has_digit {
            end += 1;
        } else {
            break;
        }
    }
    if !has_digit {
        return (s, "");
    }
    (&s[..end], s[end..].trim_start())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UserMetric {
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct UserMetrics {
    pub cpu: f32,
    pub mem: u64,
    pub activity: UserProcessActivity,
}

pub(crate) fn metric_columns(width: f32, col_width: f32, name_width: f32) -> &'static [UserMetric] {
    use UserMetric::*;
    if width >= name_width + 5.0 * col_width {
        &[Cpu, Mem, Disk, Net, Gpu]
    } else if width >= name_width + 2.0 * col_width {
        &[Cpu, Mem]
    } else {
        &[Mem]
    }
}

impl UserMetric {
    pub(crate) fn label(self, summary: Option<&SystemSummary>) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Mem => velt_core::i18n::strings().ui_users.col_memory,
            Self::Disk => summary
                .map_or(Default::default(), |s| s.process_io_source)
                .label(),
            Self::Net => summary
                .map_or(Default::default(), |s| s.process_net_source)
                .label(),
            Self::Gpu => "GPU",
        }
    }

    pub(crate) fn format_row<'a>(
        self,
        fmt: &'a mut String,
        m: UserMetrics,
        summary: Option<&SystemSummary>,
        unit: ByteUnit,
    ) -> (&'a str, bool) {
        let Some(s) = summary else {
            return ("—", true);
        };
        if self != Self::Mem && (s.telemetry_pending || m.activity.rates_pending) {
            return ("—", true);
        }
        fmt.clear();
        let quiet = match self {
            Self::Cpu if !s.cpu_pending && m.cpu.is_finite() => {
                let _ = write!(fmt, "{:.1}%", m.cpu);
                m.cpu < 0.05
            }
            Self::Mem => {
                write_mem_unit(fmt, m.mem, unit);
                m.mem == 0
            }
            Self::Disk => {
                write_rate_unit(fmt, m.activity.disk, unit);
                m.activity.disk == 0
            }
            Self::Net => {
                return (
                    m.activity.net_status.format_rate(fmt, m.activity.net, unit),
                    m.activity.net == 0,
                );
            }
            Self::Gpu if !s.gpu_pending && !s.gpu_name.is_empty() => {
                return (
                    m.activity.gpu_status.format_percent(fmt, m.activity.gpu),
                    m.activity.gpu < 0.05,
                );
            }
            _ => return ("—", true),
        };
        (fmt, quiet)
    }

    fn format_total(self, fmt: &mut String, s: Option<&SystemSummary>, unit: ByteUnit) {
        fmt.clear();
        if let Some(s) = s {
            match self {
                Self::Cpu => {
                    if let Some(cpu) = s.cpu_time_rate().or_else(|| s.cpu_rate()) {
                        let _ = write!(fmt, "{cpu:.0}%");
                    }
                }
                Self::Mem => write_mem_unit(fmt, s.memory_used_bytes, unit),
                Self::Disk
                    if !s.telemetry_pending
                        && s.disk_throughput_available
                        && s.process_io_source == velt_core::ProcessIoSource::PhysicalDisk =>
                {
                    write_rate_unit(fmt, s.disk_total_bytes_per_sec, unit);
                }
                Self::Net if s.process_net_source == velt_core::ProcessNetSource::Etw => {
                    if let Some((rx, tx)) = s.network_rates() {
                        write_rate_unit(fmt, rx.saturating_add(tx), unit);
                    }
                }
                Self::Gpu if s.widget_gpu_rate().is_some() => {
                    let _ = write!(fmt, "{:.0}%", s.gpu_utilization_percent);
                }
                _ => {}
            }
        }
        if fmt.is_empty() {
            fmt.push('—');
        }
    }
}

#[derive(Clone, Copy)]
struct PaperMetrics<'a> {
    columns: &'static [UserMetric],
    cell_width: f32,
    x: f32,
    summary: Option<&'a SystemSummary>,
}

impl PaperMetrics<'_> {
    fn draw_row(self, ui: &mut VeltUi, y: f32, h: f32, data: UserMetrics, active: bool) {
        let t = ui.theme;
        for (i, metric) in self.columns.iter().enumerate() {
            let (value, quiet) =
                metric.format_row(&mut ui.fmt_buf, data, self.summary, ui.byte_unit);
            let color = if quiet {
                t.text_3
            } else if active {
                t.accent
            } else {
                t.text_2
            };
            ui.painter.draw_text(
                value,
                Rect::new(
                    self.x + i as f32 * self.cell_width,
                    y,
                    self.cell_width - 8.0,
                    h,
                ),
                FontStyle::Mono,
                TextAlign::Right,
                &color,
            );
        }
    }
}

struct SessionProcessChild<'a> {
    pid: u32,
    name: String,
    icon_exe_path: Arc<str>,
    cpu_percent: f32,
    memory_bytes: u64,
    activity: UserProcessActivity,
    _marker: std::marker::PhantomData<&'a ()>,
}

struct SessionProcessGroup<'a> {
    group_key: String,
    icon_exe_path: Arc<str>,
    children: Vec<SessionProcessChild<'a>>,
    total_cpu: f32,
    total_mem: u64,
    activity: UserProcessActivity,
}

fn user_process_display_name(p: &velt_core::ProcessSample) -> String {
    if !p.webview_host_name.is_empty() {
        let suffix = velt_core::i18n::strings().state.webview2_suffix;
        let mut s = String::with_capacity(p.webview_host_name.len() + suffix.len());
        s.push_str(&p.webview_host_name);
        s.push_str(suffix);
        s
    } else {
        p.name.clone()
    }
}

fn user_process_icon_path(p: &velt_core::ProcessSample) -> Arc<str> {
    if !p.webview_host_exe_path.is_empty() {
        Arc::clone(&p.webview_host_exe_path)
    } else {
        Arc::clone(&p.exe_path)
    }
}

#[cfg(test)]
pub(crate) fn build_users_flat_rows(
    cached_users: &[UserSessionRow],
    expanded_sessions: &HashSet<u32>,
    expanded_user_groups: &HashSet<(u32, Arc<str>)>,
    state: &AppState,
) -> Vec<UserFlatEntry> {
    build_user_tree(
        cached_users,
        expanded_sessions,
        expanded_user_groups,
        state,
        &UserTreeMotion::default(),
    )
}

fn build_user_tree(
    cached_users: &[UserSessionRow],
    expanded_sessions: &HashSet<u32>,
    expanded_user_groups: &HashSet<(u32, Arc<str>)>,
    state: &AppState,
    motion: &UserTreeMotion,
) -> Vec<UserFlatEntry> {
    let mut flat = Vec::new();
    let pending: HashSet<_> = state
        .latest
        .iter()
        .flat_map(|snap| snap.summary.pid_rates_pending.iter().copied())
        .collect();
    for (idx, u) in cached_users.iter().enumerate() {
        let expanded = expanded_sessions.contains(&u.session_id);
        flat.push(UserFlatEntry::Session { idx, expanded });
        if (expanded || motion.shows_session_children(u.session_id))
            && let Some(snap) = state.latest.as_ref()
        {
            let mut by_key: HashMap<String, Vec<SessionProcessChild<'_>>> = HashMap::new();
            for p in snap
                .processes
                .iter()
                .filter(|p| p.session_id == u.session_id)
            {
                by_key
                    .entry(p.group_key())
                    .or_default()
                    .push(SessionProcessChild {
                        pid: p.pid,
                        name: user_process_display_name(p),
                        icon_exe_path: user_process_icon_path(p),
                        cpu_percent: p.cpu_percent,
                        memory_bytes: p.private_working_set,
                        activity: UserProcessActivity {
                            disk: p.disk_bytes_per_sec,
                            net: p.net_bps,
                            net_status: snap.summary.net_status_for(p.into()),
                            gpu: p.gpu_percent,
                            gpu_status: snap.summary.gpu_status_for(p),
                            rates_pending: pending.contains(&velt_core::ProcessKey::from(p)),
                        },
                        _marker: std::marker::PhantomData,
                    });
            }
            let mut groups: Vec<SessionProcessGroup<'_>> = by_key
                .into_iter()
                .map(|(group_key, mut children)| {
                    children.sort_unstable_by(|a, b| {
                        b.memory_bytes
                            .cmp(&a.memory_bytes)
                            .then_with(|| a.pid.cmp(&b.pid))
                    });
                    let total_cpu: f32 = children.iter().map(|c| c.cpu_percent).sum();
                    let total_mem: u64 = children.iter().map(|c| c.memory_bytes).sum();
                    let activity = children.iter().fold(
                        UserProcessActivity {
                            net_status: children[0].activity.net_status,
                            gpu_status: children[0].activity.gpu_status,
                            rates_pending: true,
                            ..Default::default()
                        },
                        |mut total, c| {
                            total.disk = total.disk.saturating_add(c.activity.disk);
                            total.net_status = total.net_status.merge(c.activity.net_status);
                            total.net = total.net.saturating_add(c.activity.net);
                            total.gpu_status = total.gpu_status.merge(c.activity.gpu_status);
                            if c.activity.gpu_status.measured() {
                                total.gpu += c.activity.gpu;
                            }
                            total.rates_pending &= c.activity.rates_pending;
                            total
                        },
                    );
                    let icon_exe_path = children
                        .iter()
                        .find(|c| !c.icon_exe_path.is_empty())
                        .map(|c| Arc::clone(&c.icon_exe_path))
                        .unwrap_or_default();
                    SessionProcessGroup {
                        group_key,
                        icon_exe_path,
                        children,
                        total_cpu,
                        total_mem,
                        activity,
                    }
                })
                .collect();
            groups.sort_unstable_by(|a, b| {
                b.total_mem
                    .cmp(&a.total_mem)
                    .then_with(|| a.group_key.cmp(&b.group_key))
            });

            for group in groups {
                if group.children.len() == 1 {
                    let child = group.children.into_iter().next().expect("len == 1");
                    flat.push(UserFlatEntry::Process {
                        pid: child.pid,
                        name: child.name,
                        icon_exe_path: child.icon_exe_path,
                        cpu_percent: child.cpu_percent,
                        memory_bytes: child.memory_bytes,
                        activity: child.activity,
                        in_group: false,
                    });
                } else {
                    let group_key: Arc<str> = Arc::from(group.group_key);
                    let group_expanded =
                        expanded_user_groups.contains(&(u.session_id, Arc::clone(&group_key)));
                    let display_name = group.children[0].name.clone();
                    flat.push(UserFlatEntry::ProcessGroup {
                        session_id: u.session_id,
                        group_key: Arc::clone(&group_key),
                        name: display_name,
                        icon_exe_path: group.icon_exe_path,
                        count: group.children.len(),
                        expanded: group_expanded,
                        cpu_percent: group.total_cpu,
                        memory_bytes: group.total_mem,
                        activity: group.activity,
                    });
                    if group_expanded || motion.shows_group_children(u.session_id, &group_key) {
                        for child in group.children {
                            flat.push(UserFlatEntry::Process {
                                pid: child.pid,
                                name: child.name,
                                icon_exe_path: child.icon_exe_path,
                                cpu_percent: child.cpu_percent,
                                memory_bytes: child.memory_bytes,
                                activity: child.activity,
                                in_group: true,
                            });
                        }
                    }
                }
            }
        }
    }
    flat
}

impl VeltUi {
    pub fn toggle_expand_user_session(&mut self, session_id: u32) -> bool {
        self.toggle_expand_user_session_at(session_id, Instant::now())
    }

    pub(crate) fn toggle_expand_user_session_at(&mut self, session_id: u32, now: Instant) -> bool {
        let open = !self.expanded_sessions.remove(&session_id);
        if open {
            self.expanded_sessions.insert(session_id);
        }
        self.users_expanded_rev = self.users_expanded_rev.wrapping_add(1);
        if !open && self.active_tab == ActiveTab::Users {
            // Input can arrive before the next paint. Drop targets beneath the
            // closing header now, while keeping the header available to reverse.
            self.hit_regions.retain(|hit| match &hit.action {
                UiAction::ToggleExpandUserGroup(id, _) => *id != session_id,
                UiAction::OpenProInspectorPid(_) => false,
                UiAction::DisconnectSession(id) | UiAction::RequestLogoffSession(id) => {
                    *id != session_id || !self.theme.style().uses_left_nav()
                }
                _ => true,
            });
        }
        if self.active_tab == ActiveTab::Users && self.motion_enabled {
            self.users_motion.change_session(
                session_id,
                open,
                now,
                motion::Ease::for_style(self.theme.style()),
            );
            true
        } else {
            false
        }
    }

    pub fn toggle_expand_user_group(&mut self, session_id: u32, group_key: Arc<str>) -> bool {
        self.toggle_expand_user_group_at(session_id, group_key, Instant::now())
    }

    pub(crate) fn toggle_expand_user_group_at(
        &mut self,
        session_id: u32,
        group_key: Arc<str>,
        now: Instant,
    ) -> bool {
        let key = (session_id, group_key);
        let open = !self.expanded_user_groups.remove(&key);
        if open {
            self.expanded_user_groups.insert(key.clone());
        }
        self.users_expanded_rev = self.users_expanded_rev.wrapping_add(1);
        if !open && self.active_tab == ActiveTab::Users {
            self.hit_regions
                .retain(|hit| !matches!(hit.action, UiAction::OpenProInspectorPid(_)));
        }
        if self.active_tab == ActiveTab::Users
            && self.motion_enabled
            && self.expanded_sessions.contains(&session_id)
        {
            self.users_motion.change_group(
                session_id,
                key.1,
                open,
                now,
                motion::Ease::for_style(self.theme.style()),
            );
            true
        } else {
            false
        }
    }

    pub(crate) fn prepare_user_rows(&mut self, state: &AppState) {
        if !self.user_cache_key.as_ref().is_some_and(|k| {
            (k.0, k.1, k.2.as_str())
                == (
                    state.view_rev,
                    self.sessions.len(),
                    state.search_query.as_str(),
                )
        }) {
            let ukey = (
                state.view_rev,
                self.sessions.len(),
                state.search_query.clone(),
            );
            self.cached_users = state.aggregate_user_sessions(&self.sessions);
            // With multiple logins, show the session overview before any process tree.
            // Only the first nonempty enumeration can choose a default for this visit.
            if !self.users_initial_expansion_done && !self.sessions.is_empty() {
                self.users_initial_expansion_done = true;
                if let [only] = self.sessions.as_slice()
                    && self.expanded_sessions.is_empty()
                {
                    self.expanded_sessions.insert(only.session_id);
                }
            }
            self.user_cache_key = Some(ukey);
            self.users_flat_key = None;
        }
        if !self.users_flat_key.as_ref().is_some_and(|k| {
            (k.0, k.1, k.2, k.3.as_str())
                == (
                    state.view_rev,
                    self.sessions.len(),
                    self.users_expanded_rev,
                    state.search_query.as_str(),
                )
        }) {
            self.users_flat_rows = build_user_tree(
                &self.cached_users,
                &self.expanded_sessions,
                &self.expanded_user_groups,
                state,
                &self.users_motion,
            );
            self.users_flat_key = Some((
                state.view_rev,
                self.sessions.len(),
                self.users_expanded_rev,
                state.search_query.clone(),
            ));
        }
    }

    #[inline(never)]
    pub(crate) fn draw_users_tab(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        self.prepare_user_rows(state);
        let rows = std::mem::take(&mut self.cached_users);
        let flat = std::mem::take(&mut self.users_flat_rows);
        let mut label_buf = std::mem::take(&mut self.label_buf);
        let us = &velt_core::i18n::strings().ui_users;
        let is_en = velt_core::i18n::is_en();
        let is_dark = t.mode == ThemeMode::Dark;

        // ── 1. Top Sky Editorial Headline (`UsersLine` in Headline.tsx) ──
        let total_sessions = rows.len();
        let active_sessions = rows
            .iter()
            .filter(|u| u.state == SessionState::Active)
            .count();
        let body = self.draw_page_header(r, "", "", "");
        let filter_w = (r.w * 0.44).min(320.0);
        let filter = Rect::new(r.x + r.w - 28.0 - filter_w, r.y + 12.0, filter_w, 32.0);
        let title_w = (filter.x - r.x - 44.0).max(1.0);
        let title_clip = self
            .painter
            .push_clip(Rect::new(r.x + 28.0, r.y + 12.0, title_w, 32.0));
        if self.session_read_state == SessionReadState::Ready {
            let hx = r.x + 28.0;
            let hy = r.y + 12.0;
            let hh = 32.0;
            label_buf.clear();
            let _ = write!(label_buf, "{total_sessions}");
            let n1_w = self.draw_rolling_text(
                6,
                &label_buf,
                Rect::new(hx, hy, 80.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            let s1 = if is_en && total_sessions == 1 {
                " session"
            } else if is_en {
                " sessions"
            } else {
                " 个会话"
            };
            let s1_w = self.painter.measure_text_width(s1, FontStyle::Headline);
            self.painter.draw_text(
                s1,
                Rect::new(hx + n1_w, hy, s1_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            let comma = if is_en { ", " } else { "，" };
            let c_w = self.painter.measure_text_width(comma, FontStyle::Headline);
            self.painter.draw_text(
                comma,
                Rect::new(hx + n1_w + s1_w, hy, c_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_2,
            );
            label_buf.clear();
            if is_en {
                let _ = write!(label_buf, "{active_sessions}");
            } else {
                let _ = write!(label_buf, "{active_sessions} 个");
            }
            let ax = hx + n1_w + s1_w + c_w;
            let a_w = self
                .painter
                .measure_text_width(&label_buf, FontStyle::Headline);
            self.painter.draw_text(
                &label_buf,
                Rect::new(ax, hy, a_w + 4.0, hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            let tail = if is_en { " in use" } else { "正在使用" };
            self.painter.draw_text(
                tail,
                Rect::new(ax + a_w, hy, (hx + title_w - (ax + a_w)).max(1.0), hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_2,
            );
        } else {
            self.painter.draw_text(
                velt_core::i18n::choose("用户会话", "User sessions"),
                Rect::new(r.x + 28.0, r.y + 12.0, title_w, 32.0),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
        }
        drop(title_clip);
        self.draw_users_filter(filter, &state.search_query);

        // ── 2. Column Header with Rolling System Totals (`Users.tsx` lines 54–62) ──
        let pad_x = 26.0;
        let content_x = body.x + pad_x;
        let content_w = (body.w - pad_x * 2.0).max(160.0);
        let scale = self.painter.font_scale().max(1.0);
        let wide_action_w = if is_en { 168.0 * scale } else { 132.0 * scale };
        let cell_width = (104.0 * scale).ceil();
        let name_width = 246.0 * scale;
        let compact = content_w < name_width + 2.0 * cell_width + wide_action_w;
        let act_w = if compact { 42.0 } else { wide_action_w };
        let columns = metric_columns(content_w - act_w, cell_width, name_width);
        let user_w = (content_w - columns.len() as f32 * cell_width - act_w).max(0.0);
        let metrics = PaperMetrics {
            columns,
            cell_width,
            x: content_x + user_w,
            summary: state.latest.as_ref().map(|s| &s.summary),
        };
        let act_x = content_x + content_w - act_w;

        let hdr_y = body.y + 8.0;
        let hdr_h = 48.0;
        self.painter.draw_text(
            if is_en {
                "User and session"
            } else {
                "用户与会话"
            },
            Rect::new(content_x, hdr_y + hdr_h - 22.0, user_w, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );

        for (i, metric) in columns.iter().enumerate() {
            metric.format_total(&mut label_buf, metrics.summary, self.byte_unit);
            let x = metrics.x + i as f32 * cell_width;
            let right = x + cell_width - 8.0;
            let (number, unit) = split_num_unit(&label_buf);
            let unit_w = if unit.is_empty() {
                0.0
            } else {
                self.painter.measure_text_width(unit, FontStyle::Small) + 3.0
            };
            self.draw_rolling_text(
                7 + *metric as usize,
                number,
                Rect::new(x, hdr_y + 2.0, (right - unit_w - x).max(1.0), 26.0),
                FontStyle::SubFigure,
                TextAlign::Right,
                &t.text_1,
            );
            if unit_w > 0.0 {
                self.painter.draw_text(
                    unit,
                    Rect::new(right - unit_w + 2.0, hdr_y + 7.0, unit_w, 18.0),
                    FontStyle::Small,
                    TextAlign::Right,
                    &t.text_2,
                );
            }
            self.painter.draw_text(
                metric.label(metrics.summary),
                Rect::new(x, hdr_y + hdr_h - 20.0, cell_width - 8.0, 17.0),
                FontStyle::Small,
                TextAlign::Right,
                &t.text_3,
            );
        }
        let hdr_line_y = (hdr_y + hdr_h).round() + 0.5;
        self.painter.draw_line(
            content_x,
            hdr_line_y,
            content_x + content_w,
            hdr_line_y,
            1.0,
            &t.border,
        );

        // ── 3. Variable-Height Virtualized Session & Process List (zero heap alloc) ──
        const SESSION_H: f32 = 72.0;
        const CHILD_H: f32 = 36.0;
        let list_top = hdr_y + hdr_h + 4.0;
        let list_vp = Rect::new(
            body.x,
            list_top,
            body.w,
            (body.y + body.h - list_top).max(40.0),
        );
        if rows.is_empty() {
            self.list_scroll.viewport = list_vp;
            self.list_scroll.content_h = 0.0;
            self.list_scroll.clamp(list_vp.h, 0.0);
            let (message, hint) = match self.session_read_state {
                SessionReadState::Loading => (us.loading_sessions, ""),
                SessionReadState::Failed => (us.session_read_failed, us.session_read_retry),
                SessionReadState::Ready if state.search_query.trim().is_empty() => (
                    velt_core::i18n::choose("暂无用户会话", "No user sessions"),
                    "",
                ),
                SessionReadState::Ready => (
                    velt_core::i18n::choose("未找到匹配的用户会话", "No matching user sessions"),
                    "",
                ),
            };
            self.painter.draw_text(
                message,
                Rect::new(content_x, list_top + 28.0, content_w, 32.0),
                FontStyle::BodyMedium,
                TextAlign::Center,
                &t.text_2,
            );
            if !hint.is_empty() {
                self.painter.draw_text(
                    hint,
                    Rect::new(content_x, list_top + 60.0, content_w, 24.0),
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_2,
                );
            }
            self.cached_users = rows;
            self.users_flat_rows = flat;
            self.label_buf = label_buf;
            return;
        }
        let mut geometry = std::mem::take(&mut self.users_row_geometry);
        let total_h = layout_rows(
            &mut geometry,
            &flat,
            &rows,
            &self.users_motion,
            self.own_session_id,
            TreeDimensions {
                session: SESSION_H,
                process: CHILD_H,
                footer: 0.0,
                gap: 0.0,
            },
        );
        self.list_scroll.viewport = list_vp;
        self.list_scroll.content_h = total_h + 16.0;
        self.list_scroll.clamp(list_vp.h, total_h + 16.0);
        let scroll_off = self.list_scroll.offset;

        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(list_vp);

        let expanded_bg = fade_color(t.ink, if is_dark { 0.048 } else { 0.028 });
        // 20px chevron + 14px gap (`Users.tsx` `gap-3.5`) + 18px avatar radius
        let avatar_cx = content_x + 20.0 + 14.0 + 18.0;
        let origin_y = list_top - scroll_off;
        let visible_top = list_vp.y - origin_y;
        let visible_bottom = visible_top + list_vp.h;
        for (entry, g) in flat.iter().zip(&geometry) {
            if let UserFlatEntry::Session { expanded, .. } = entry {
                let top = origin_y + g.top;
                let bottom = origin_y + g.bottom + 6.0;
                if (*expanded || g.chevron > 0.0)
                    && bottom >= list_vp.y
                    && top <= list_vp.y + list_vp.h
                {
                    self.painter.fill_rounded_rect(
                        Rect::new(content_x - 10.0, top, content_w + 20.0, bottom - top),
                        14.0,
                        &fade_color(expanded_bg, g.chevron),
                    );
                }
            }
        }

        for (disp_i, (entry, g)) in flat.iter().zip(&geometry).enumerate() {
            if !g.is_visible(visible_top, visible_bottom) {
                continue;
            }
            let ry = origin_y + g.top;
            let is_session = matches!(entry, UserFlatEntry::Session { .. });
            let row_h = if is_session { SESSION_H } else { CHILD_H };
            let rr = Rect::new(content_x - 8.0, ry, content_w + 16.0, row_h);
            let hovered = g.branch.interactive
                && !self.any_overlay_open()
                && !self.col_menu_open
                && list_vp.contains(self.hover_pos.0, self.hover_pos.1)
                && rr.contains(self.hover_pos.0, self.hover_pos.1);
            let top = g.visible_top.max(visible_top);
            let bottom = g.visible_bottom.min(visible_bottom);
            let crop = Rect::new(list_vp.x, origin_y + top, list_vp.w, bottom - top);
            let _row_clip =
                (!is_session && g.branch.fraction < 1.0).then(|| self.painter.push_clip(crop));
            let _opacity = self.painter.push_opacity(crop, g.branch.opacity);

            match entry {
                UserFlatEntry::Session { idx, expanded } => {
                    let Some(u) = rows.get(*idx) else {
                        continue;
                    };
                    let is_active = u.state == SessionState::Active;
                    let is_own = self.own_session_id == Some(u.session_id);
                    let is_ctx = self.is_context_session(u.session_id);
                    if !*expanded && (is_ctx || hovered) {
                        self.painter.fill_rounded_rect(
                            rr,
                            12.0,
                            &fade_color(t.ink, if is_ctx { 0.05 } else { 0.025 }),
                        );
                    } else if *expanded && hovered {
                        self.painter
                            .fill_rounded_rect(rr, 12.0, &fade_color(t.ink, 0.02));
                    }
                    if !*expanded {
                        let sep_y = (ry + row_h).round() - 0.5;
                        self.painter.draw_line(
                            content_x,
                            sep_y,
                            content_x + content_w,
                            sep_y,
                            1.0,
                            &t.border,
                        );
                    }

                    // Expand chevron button (`20x20`, smoothly rotates 0° -> 90° on expand)
                    let chev_box = Rect::new(content_x, ry + (row_h - 20.0) * 0.5, 20.0, 20.0);
                    if *expanded {
                        self.painter.fill_rounded_rect(
                            chev_box,
                            6.0,
                            &fade_color(t.ink, if is_dark { 0.10 } else { 0.06 }),
                        );
                    }

                    widgets::draw_chevron_t(
                        &self.painter,
                        Rect::new(chev_box.x + 2.0, chev_box.y + 2.0, 16.0, 16.0),
                        g.chevron,
                        if *expanded || hovered {
                            t.text_1
                        } else {
                            t.text_3
                        },
                    );
                    self.push_hit(
                        Rect::new(content_x, ry, act_x - content_x, row_h),
                        UiAction::ToggleExpandSession(u.session_id),
                    );

                    // 36px circular user avatar matching `Users.tsx`
                    let av_cy = ry + row_h * 0.5;
                    let av_r = 18.0;
                    let initial_col = match (is_own, u.state) {
                        (true, _) => {
                            self.painter.fill_circle(avatar_cx, av_cy, av_r, &t.ink);
                            t.ink_inv
                        }
                        (
                            false,
                            SessionState::Active | SessionState::Connected | SessionState::Idle,
                        ) => {
                            self.painter.fill_circle(
                                avatar_cx,
                                av_cy,
                                av_r,
                                &fade_color(t.ink, if is_dark { 0.12 } else { 0.075 }),
                            );
                            t.text_1
                        }
                        _ => {
                            self.painter.stroke_rounded_rect(
                                Rect::new(avatar_cx - av_r, av_cy - av_r, av_r * 2.0, av_r * 2.0),
                                av_r,
                                1.5,
                                &fade_color(t.ink, 0.18),
                            );
                            t.text_3
                        }
                    };
                    let mut init_buf = [0u8; 4];
                    let init_char = u
                        .username
                        .chars()
                        .next()
                        .map(|c| c.to_ascii_uppercase())
                        .unwrap_or('U');
                    let init_str = init_char.encode_utf8(&mut init_buf);
                    self.painter.draw_text(
                        init_str,
                        Rect::new(avatar_cx - av_r, av_cy - av_r, av_r * 2.0, av_r * 2.0),
                        FontStyle::BodyMedium,
                        TextAlign::Center,
                        &initial_col,
                    );

                    // Two-line user identity + soft process-count pill
                    let info_x = avatar_cx + av_r + 14.0;
                    let info_w = (content_x + user_w - info_x - 8.0).max(1.0);
                    let uname = u.username.as_str();
                    label_buf.clear();
                    if state.latest.is_some() {
                        let _ = write!(
                            label_buf,
                            "{} {}",
                            u.process_count,
                            if is_en && u.process_count == 1 {
                                "proc"
                            } else {
                                us.proc_count_suffix
                            }
                        );
                    }
                    let pill_w = (self
                        .painter
                        .measure_text_width(&label_buf, FontStyle::Small)
                        + 12.0)
                        .max(42.0);
                    let intrinsic_name_w = self
                        .painter
                        .measure_text_width(uname, FontStyle::BodyMedium)
                        .ceil()
                        + 2.0;
                    let show_pill =
                        !label_buf.is_empty() && intrinsic_name_w + pill_w + 8.0 <= info_w;
                    let uname_w = intrinsic_name_w.min(info_w);
                    self.painter.draw_text(
                        uname,
                        Rect::new(info_x, ry + 17.0, uname_w, 20.0),
                        FontStyle::BodyMedium,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    let pill_x = info_x + uname_w + 8.0;
                    if show_pill {
                        let pill_r = Rect::new(pill_x, ry + 18.0, pill_w, 18.0);
                        self.painter.fill_rounded_rect(
                            pill_r,
                            6.0,
                            &fade_color(t.ink, if is_dark { 0.09 } else { 0.055 }),
                        );
                        self.painter.draw_text(
                            &label_buf,
                            pill_r,
                            FontStyle::Small,
                            TextAlign::Center,
                            &t.text_3,
                        );
                    }

                    // Line 2: human-readable session type + state
                    let st_label = match u.state {
                        SessionState::Active => us.state_active,
                        SessionState::Connected => us.state_connected,
                        SessionState::Disconnected => us.state_disconnected,
                        SessionState::Idle => us.state_idle,
                        SessionState::Listen => us.state_listen,
                        SessionState::Other(_) => us.state_other,
                    };
                    label_buf.clear();
                    if is_own {
                        label_buf.push_str(velt_core::i18n::choose("当前会话", "Current session"));
                    } else {
                        label_buf.push_str(st_label);
                    }
                    let _ = write!(label_buf, " · #{}", u.session_id);
                    if !u.session_name.is_empty() {
                        let _ = write!(label_buf, " · {}", u.session_name);
                    }
                    self.painter.draw_text(
                        &label_buf,
                        Rect::new(info_x, ry + 39.0, info_w, 16.0),
                        FontStyle::Small,
                        TextAlign::Left,
                        &t.text_3,
                    );

                    metrics.draw_row(
                        self,
                        ry,
                        row_h,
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
                        is_active,
                    );

                    // Keep the management actions visible without losing metrics on narrow windows.
                    if !is_own {
                        if compact {
                            let menu = Rect::new(act_x + 8.0, av_cy - 16.0, 32.0, 32.0);
                            let menu_hover =
                                hovered && menu.contains(self.hover_pos.0, self.hover_pos.1);
                            self.painter.fill_rounded_rect(
                                menu,
                                8.0,
                                &fade_color(t.ink, if menu_hover || is_ctx { 0.12 } else { 0.055 }),
                            );
                            for dx in [-5.0, 0.0, 5.0] {
                                self.painter
                                    .fill_circle(menu.x + 16.0 + dx, av_cy, 1.4, &t.text_2);
                            }
                            self.push_hit(menu, UiAction::OpenUserSessionMenu);
                        } else {
                            let verified = self.user_session_can_manage(u.session_id);
                            let btn_h = 26.0;
                            let btn_y = ry + (row_h - btn_h) * 0.5;
                            let logoff_w = if is_en { 66.0 } else { 52.0 };
                            let logoff_r =
                                Rect::new(act_x + act_w - logoff_w, btn_y, logoff_w, btn_h);
                            let logoff_hov = !self.any_overlay_open()
                                && !self.col_menu_open
                                && logoff_r.contains(self.hover_pos.0, self.hover_pos.1);
                            self.painter.fill_rounded_rect(
                                logoff_r,
                                7.0,
                                &fade_color(t.danger, if logoff_hov { 0.18 } else { 0.10 }),
                            );
                            self.painter.draw_text(
                                us.btn_logoff,
                                logoff_r,
                                FontStyle::Small,
                                TextAlign::Center,
                                &if verified { t.danger } else { t.text_3 },
                            );
                            if verified {
                                self.push_hit(
                                    logoff_r,
                                    UiAction::RequestLogoffSession(u.session_id),
                                );
                            }

                            if u.state != SessionState::Disconnected {
                                let disc_w = if is_en { 74.0 } else { 52.0 };
                                let disc_r =
                                    Rect::new(logoff_r.x - 6.0 - disc_w, btn_y, disc_w, btn_h);
                                let disc_hov = !self.any_overlay_open()
                                    && !self.col_menu_open
                                    && disc_r.contains(self.hover_pos.0, self.hover_pos.1);
                                self.painter.fill_rounded_rect(
                                    disc_r,
                                    7.0,
                                    &fade_color(t.ink, if disc_hov { 0.12 } else { 0.065 }),
                                );
                                self.painter.draw_text(
                                    us.btn_disconnect,
                                    disc_r,
                                    FontStyle::Small,
                                    TextAlign::Center,
                                    &if verified { t.text_1 } else { t.text_3 },
                                );
                                if verified {
                                    self.push_hit(
                                        disc_r,
                                        UiAction::DisconnectSession(u.session_id),
                                    );
                                }
                            }
                        }
                    }

                    let title_start = self.context_titles.len();
                    if !u.domain.is_empty() {
                        let _ = write!(self.context_titles, "{}\\", u.domain);
                    }
                    let _ = write!(self.context_titles, "{} · #{}", u.username, u.session_id);
                    self.rclick_regions.push(RClickRegion {
                        rect: rr,
                        title: title_start..self.context_titles.len(),
                        target: ContextTarget::UserSession {
                            session_id: u.session_id,
                        },
                    });
                }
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
                } => {
                    let is_last_child = flat
                        .get(disp_i + 1)
                        .is_none_or(|n| matches!(n, UserFlatEntry::Session { .. }));
                    if hovered {
                        self.painter.fill_rounded_rect(
                            Rect::new(
                                content_x + 64.0,
                                ry + 1.0,
                                (content_w - 64.0).max(40.0),
                                row_h - 2.0,
                            ),
                            8.0,
                            &fade_color(t.surface, 0.78),
                        );
                    }
                    // Tree guide rail aligned with 36px avatar center (`Users.tsx`)
                    let gx = avatar_cx.round() + 0.5;
                    let cy = (ry + row_h * 0.5).round() + 0.5;
                    let rail_end = if is_last_child { cy } else { ry + row_h };
                    self.painter.draw_line(gx, ry, gx, rail_end, 1.0, &t.border);
                    self.painter
                        .draw_line(gx, cy, gx + 14.0, cy, 1.0, &t.border);

                    let chev_r = Rect::new(avatar_cx + 16.0, ry + (row_h - 14.0) * 0.5, 14.0, 14.0);

                    widgets::draw_chevron_t(
                        &self.painter,
                        chev_r,
                        g.chevron,
                        if hovered { t.text_1 } else { t.text_3 },
                    );
                    if g.branch.interactive {
                        self.push_hit(
                            Rect::new(content_x + 40.0, ry, (content_w - 40.0).max(40.0), row_h),
                            UiAction::ToggleExpandUserGroup(*session_id, Arc::clone(group_key)),
                        );
                    }

                    let icon_r = Rect::new(
                        chev_r.x + chev_r.w + 4.0,
                        ry + (row_h - 16.0) * 0.5,
                        16.0,
                        16.0,
                    );
                    self.draw_process_icon(icon_exe_path, icon_r);

                    let name_x = icon_r.x + icon_r.w + 8.0;
                    let cnt_str = format_text(&mut label_buf, format_args!("{count}"));
                    let badge_w = (self
                        .painter
                        .measure_text_width(cnt_str, FontStyle::SmallMono)
                        + 12.0)
                        .max(22.0);
                    let name_avail = (content_x + user_w - name_x - badge_w - 12.0).max(40.0);
                    let name_w = self
                        .painter
                        .measure_text_width(name, FontStyle::Body)
                        .min(name_avail);
                    self.painter.draw_text(
                        name,
                        Rect::new(name_x, ry, name_w + 2.0, row_h),
                        FontStyle::Body,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    let badge_x = name_x + name_w + 8.0;
                    if badge_x + badge_w <= content_x + user_w - 4.0 {
                        let badge_r = Rect::new(badge_x, ry + (row_h - 18.0) * 0.5, badge_w, 18.0);
                        self.painter.fill_rounded_rect(
                            badge_r,
                            6.0,
                            &fade_color(t.ink, if is_dark { 0.09 } else { 0.055 }),
                        );
                        self.painter.draw_text(
                            cnt_str,
                            badge_r,
                            FontStyle::SmallMono,
                            TextAlign::Center,
                            &t.text_2,
                        );
                    }

                    metrics.draw_row(
                        self,
                        ry,
                        row_h,
                        UserMetrics {
                            cpu: *cpu_percent,
                            mem: *memory_bytes,
                            activity: *activity,
                        },
                        false,
                    );
                }
                UserFlatEntry::Process {
                    pid,
                    name,
                    icon_exe_path,
                    cpu_percent,
                    memory_bytes,
                    activity,
                    in_group,
                    ..
                } => {
                    let is_last_child = flat
                        .get(disp_i + 1)
                        .is_none_or(|n| matches!(n, UserFlatEntry::Session { .. }));
                    if hovered {
                        self.painter.fill_rounded_rect(
                            Rect::new(
                                content_x + 64.0,
                                ry + 1.0,
                                (content_w - 64.0).max(40.0),
                                row_h - 2.0,
                            ),
                            8.0,
                            &fade_color(t.surface, 0.78),
                        );
                    }
                    // Tree guide rail aligned with 36px avatar center
                    let gx = avatar_cx.round() + 0.5;
                    let cy = (ry + row_h * 0.5).round() + 0.5;
                    let rail_end = if is_last_child { cy } else { ry + row_h };
                    self.painter.draw_line(gx, ry, gx, rail_end, 1.0, &t.border);
                    let icon_x = if *in_group {
                        let sub_x = (avatar_cx + 22.0).round() + 0.5;
                        self.painter.draw_line(sub_x, ry, sub_x, cy, 1.0, &t.border);
                        self.painter
                            .draw_line(sub_x, cy, sub_x + 10.0, cy, 1.0, &t.border);
                        avatar_cx + 36.0
                    } else {
                        self.painter
                            .draw_line(gx, cy, gx + 14.0, cy, 1.0, &t.border);
                        avatar_cx + 18.0
                    };
                    let icon_r = Rect::new(icon_x, ry + (row_h - 16.0) * 0.5, 16.0, 16.0);
                    self.draw_process_icon(icon_exe_path, icon_r);

                    let name_x = icon_r.x + icon_r.w + 8.0;
                    let pid_str = format_text(&mut label_buf, format_args!("PID {pid}"));
                    let pid_w = self
                        .painter
                        .measure_text_width(pid_str, FontStyle::SmallMono)
                        + 6.0;
                    let name_style = if *in_group {
                        FontStyle::Small
                    } else {
                        FontStyle::Body
                    };
                    let name_avail = (content_x + user_w - name_x - pid_w - 8.0).max(40.0);
                    let name_w = self
                        .painter
                        .measure_text_width(name, name_style)
                        .min(name_avail);
                    self.painter.draw_text(
                        name,
                        Rect::new(name_x, ry, name_w + 2.0, row_h),
                        name_style,
                        TextAlign::Left,
                        &if *in_group { t.text_2 } else { t.text_1 },
                    );
                    let pid_x = name_x + name_w + 8.0;
                    if pid_x + pid_w <= content_x + user_w {
                        self.painter.draw_text(
                            pid_str,
                            Rect::new(pid_x, ry, pid_w, row_h),
                            FontStyle::SmallMono,
                            TextAlign::Left,
                            &t.text_3,
                        );
                    }
                    if g.branch.interactive {
                        self.push_hit(
                            Rect::new(content_x + 40.0, ry, (content_w - 40.0).max(40.0), row_h),
                            UiAction::OpenProInspectorPid(*pid),
                        );
                    }

                    metrics.draw_row(
                        self,
                        ry,
                        row_h,
                        UserMetrics {
                            cpu: *cpu_percent,
                            mem: *memory_bytes,
                            activity: *activity,
                        },
                        false,
                    );
                }
            }
        }
        drop(_clip);
        self.draw_scrollbar();
        self.clip_regions_since(
            hit_start,
            dbl_start,
            rclick_start,
            self.list_scroll.viewport,
        );
        self.cached_users = rows;
        self.users_flat_rows = flat;
        self.users_row_geometry = geometry;
        self.label_buf = label_buf;
    }

    fn draw_users_filter(&mut self, rect: Rect, query: &str) {
        let t = self.theme;
        let focused = self.is_input_focused(FocusedInput::Search);
        self.search_rect = rect;
        self.sync_search_caret_bounds(query);
        self.draw_text_input(TextInputSpec {
            rect,
            input: InputSlot::Search,
            text: query,
            placeholder: velt_core::i18n::strings().ui_nav.search_users_placeholder,
            font: FontStyle::Small,
            radius: 8.0,
            bg: if focused {
                t.raised
            } else {
                fade_color(t.raised, 0.68)
            },
            border: if focused { t.focus } else { t.border },
            pad_left: 28.0,
            pad_right: 10.0,
            focused,
            alpha: 1.0,
            focus_action: Some(UiAction::FocusSearch),
            clear_action: (!query.is_empty()).then_some((
                UiAction::ClearSearch,
                widgets::CloseBtnStyle::Pill,
                !self.any_overlay_open() && !self.col_menu_open,
            )),
        });
        let (cx, cy) = (rect.x + 13.0, rect.y + 15.0);
        self.painter.stroke_circle(cx, cy, 4.0, 1.25, &t.text_3);
        self.painter
            .draw_line(cx + 2.8, cy + 2.8, cx + 5.5, cy + 5.5, 1.25, &t.text_3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use velt_core::{ProcessSample, SystemSnapshot, UserSession};

    fn make_proc(
        base: &ProcessSample,
        pid: u32,
        session_id: u32,
        name: &str,
        cpu: f32,
        mem_mb: u64,
    ) -> ProcessSample {
        let mut p = base.clone();
        p.pid = pid;
        p.session_id = session_id;
        p.name = name.to_owned();
        p.cpu_percent = cpu;
        p.private_working_set = mem_mb * 1024 * 1024;
        p
    }

    #[test]
    fn users_tab_groups_same_name_processes_and_toggles_expand()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut collector = velt_core::SystemCollector::new()?;
        let mut snap: SystemSnapshot = collector.collect()?;
        let base = snap.processes[0].clone();
        snap.processes = vec![
            make_proc(&base, 200, 1, "msedge.exe", 1.5, 160),
            make_proc(&base, 201, 1, "MsEdge.EXE", 2.0, 260),
            make_proc(&base, 202, 1, "MSEDGE.exe", 0.5, 180),
            make_proc(&base, 300, 1, "explorer.exe", 0.8, 400),
            make_proc(&base, 400, 1, "chrome.exe", 1.0, 150),
            make_proc(&base, 401, 1, "chrome.exe", 0.4, 150),
            make_proc(&base, 999, 2, "msedge.exe", 9.9, 999),
        ];

        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(snap));
        let sessions = vec![UserSession {
            session_id: 1,
            username: "XingLingQAQ".to_owned(),
            domain: "WIN-HOST".to_owned(),
            session_name: "RDP-Tcp#1".to_owned(),
            state: SessionState::Active,
            logon_time: 100,
        }];
        let cached_users = state.aggregate_user_sessions(&sessions);

        let mut ui = VeltUi::new(96)?;
        ui.expanded_sessions.insert(1);

        // Default: groups are collapsed, ordered by total memory desc:
        // msedge.exe (600 MB, 3) > explorer.exe (400 MB, 1) > chrome.exe (300 MB, 2)
        let rows = build_users_flat_rows(
            &cached_users,
            &ui.expanded_sessions,
            &ui.expanded_user_groups,
            &state,
        );
        assert_eq!(rows.len(), 4);
        assert!(matches!(
            rows[0],
            UserFlatEntry::Session { expanded: true, .. }
        ));
        match &rows[1] {
            UserFlatEntry::ProcessGroup {
                session_id,
                group_key,
                name,
                count,
                expanded,
                cpu_percent,
                memory_bytes,
                ..
            } => {
                assert_eq!(*session_id, 1);
                assert_eq!(group_key.as_ref(), "msedge.exe");
                assert_eq!(name, "MsEdge.EXE");
                assert_eq!(*count, 3);
                assert!(!*expanded);
                assert!((*cpu_percent - 4.0).abs() < 1e-4);
                assert_eq!(*memory_bytes, 600 * 1024 * 1024);
            }
            other => panic!("expected msedge ProcessGroup, got {other:?}"),
        }
        match &rows[2] {
            UserFlatEntry::Process {
                pid,
                name,
                in_group,
                memory_bytes,
                ..
            } => {
                assert_eq!(*pid, 300);
                assert_eq!(name, "explorer.exe");
                assert!(!*in_group);
                assert_eq!(*memory_bytes, 400 * 1024 * 1024);
            }
            other => panic!("expected standalone explorer Process, got {other:?}"),
        }
        match &rows[3] {
            UserFlatEntry::ProcessGroup {
                count,
                expanded,
                cpu_percent,
                memory_bytes,
                ..
            } => {
                assert_eq!(*count, 2);
                assert!(!*expanded);
                assert!((*cpu_percent - 1.4).abs() < 1e-4);
                assert_eq!(*memory_bytes, 300 * 1024 * 1024);
            }
            other => panic!("expected chrome ProcessGroup, got {other:?}"),
        }

        // Expand msedge.exe group: 3 child rows appear in memory-descending order (201, 202, 200).
        let rev_before = ui.users_expanded_rev;
        ui.toggle_expand_user_group(1, Arc::from("msedge.exe"));
        assert_ne!(ui.users_expanded_rev, rev_before);
        let expanded_rows = build_users_flat_rows(
            &cached_users,
            &ui.expanded_sessions,
            &ui.expanded_user_groups,
            &state,
        );
        assert_eq!(expanded_rows.len(), 7);
        assert!(matches!(
            expanded_rows[1],
            UserFlatEntry::ProcessGroup { expanded: true, .. }
        ));
        let child_pids: Vec<u32> = expanded_rows[2..5]
            .iter()
            .map(|e| match e {
                UserFlatEntry::Process { pid, in_group, .. } => {
                    assert!(*in_group);
                    *pid
                }
                other => panic!("expected grouped child Process, got {other:?}"),
            })
            .collect();
        assert_eq!(child_pids, vec![201, 202, 200]);

        // Collapse msedge.exe group back.
        ui.toggle_expand_user_group(1, Arc::from("msedge.exe"));
        let collapsed_rows = build_users_flat_rows(
            &cached_users,
            &ui.expanded_sessions,
            &ui.expanded_user_groups,
            &state,
        );
        assert_eq!(collapsed_rows.len(), 4);
        Ok(())
    }

    #[test]
    fn users_tab_splits_webview2_by_host_app_with_host_icons()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut collector = velt_core::SystemCollector::new()?;
        let mut snap: SystemSnapshot = collector.collect()?;
        let base = snap.processes[0].clone();

        let mut wv_a1 = make_proc(&base, 501, 1, "msedgewebview2.exe", 2.0, 200);
        wv_a1.webview_host_name = Arc::from("Notion");
        wv_a1.webview_host_exe_path = Arc::from(r"C:\Apps\Notion.exe");
        let mut wv_a2 = make_proc(&base, 502, 1, "msedgewebview2.exe", 1.0, 100);
        wv_a2.webview_host_name = Arc::from("Notion");
        wv_a2.webview_host_exe_path = Arc::from(r"C:\Apps\Notion.exe");

        let mut wv_b1 = make_proc(&base, 601, 1, "msedgewebview2.exe", 3.0, 300);
        wv_b1.webview_host_name = Arc::from("Discord");
        wv_b1.webview_host_exe_path = Arc::from(r"C:\Apps\Discord.exe");
        let mut wv_b2 = make_proc(&base, 602, 1, "msedgewebview2.exe", 1.5, 150);
        wv_b2.webview_host_name = Arc::from("Discord");
        wv_b2.webview_host_exe_path = Arc::from(r"C:\Apps\Discord.exe");

        snap.processes = vec![wv_a1, wv_a2, wv_b1, wv_b2];
        let mut state = AppState::new();
        state.apply_snapshot(Arc::new(snap));
        let sessions = vec![UserSession {
            session_id: 1,
            username: "Dev".to_owned(),
            domain: "HOST".to_owned(),
            session_name: "Console".to_owned(),
            state: SessionState::Active,
            logon_time: 100,
        }];
        let cached_users = state.aggregate_user_sessions(&sessions);
        let mut ui = VeltUi::new(96)?;
        ui.expanded_sessions.insert(1);

        let rows = build_users_flat_rows(
            &cached_users,
            &ui.expanded_sessions,
            &ui.expanded_user_groups,
            &state,
        );
        assert_eq!(
            rows.len(),
            3,
            "session + Discord WebView2 + Notion WebView2"
        );
        match &rows[1] {
            UserFlatEntry::ProcessGroup {
                group_key,
                name,
                icon_exe_path,
                count,
                memory_bytes,
                ..
            } => {
                assert_eq!(group_key.as_ref(), "msedgewebview2.exe::discord");
                assert_eq!(name, "Discord (WebView2)");
                assert_eq!(icon_exe_path.as_ref(), r"C:\Apps\Discord.exe");
                assert_eq!(*count, 2);
                assert_eq!(*memory_bytes, 450 * 1024 * 1024);
            }
            other => panic!("expected Discord WebView2 group, got {other:?}"),
        }
        match &rows[2] {
            UserFlatEntry::ProcessGroup {
                group_key,
                name,
                icon_exe_path,
                count,
                memory_bytes,
                ..
            } => {
                assert_eq!(group_key.as_ref(), "msedgewebview2.exe::notion");
                assert_eq!(name, "Notion (WebView2)");
                assert_eq!(icon_exe_path.as_ref(), r"C:\Apps\Notion.exe");
                assert_eq!(*count, 2);
                assert_eq!(*memory_bytes, 300 * 1024 * 1024);
            }
            other => panic!("expected Notion WebView2 group, got {other:?}"),
        }
        Ok(())
    }
}
