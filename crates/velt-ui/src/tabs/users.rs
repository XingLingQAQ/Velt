//! User sessions tab with expandable per-session process breakdown.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::Arc;

use crate::components::widgets;
use crate::painter::{FontStyle, Rect, TextAlign};
use crate::theme::ThemeMode;
use crate::*;
use velt_core::SessionState;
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

struct SessionProcessChild<'a> {
    pid: u32,
    name: String,
    icon_exe_path: Arc<str>,
    cpu_percent: f32,
    memory_bytes: u64,
    _marker: std::marker::PhantomData<&'a ()>,
}

struct SessionProcessGroup<'a> {
    group_key: String,
    icon_exe_path: Arc<str>,
    children: Vec<SessionProcessChild<'a>>,
    total_cpu: f32,
    total_mem: u64,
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

pub(crate) fn build_users_flat_rows(
    cached_users: &[UserSessionRow],
    expanded_sessions: &HashSet<u32>,
    expanded_user_groups: &HashSet<(u32, Arc<str>)>,
    state: &AppState,
) -> Vec<UserFlatEntry> {
    let mut flat = Vec::new();
    for (idx, u) in cached_users.iter().enumerate() {
        let expanded = expanded_sessions.contains(&u.session_id);
        flat.push(UserFlatEntry::Session { idx, expanded });
        if expanded && let Some(snap) = state.latest.as_ref() {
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
                        in_group: false,
                    });
                } else {
                    let group_key: Arc<str> = Arc::from(group.group_key);
                    let group_expanded =
                        expanded_user_groups.contains(&(u.session_id, Arc::clone(&group_key)));
                    let display_name = group.children[0].name.clone();
                    flat.push(UserFlatEntry::ProcessGroup {
                        session_id: u.session_id,
                        group_key,
                        name: display_name,
                        icon_exe_path: group.icon_exe_path,
                        count: group.children.len(),
                        expanded: group_expanded,
                        cpu_percent: group.total_cpu,
                        memory_bytes: group.total_mem,
                    });
                    if group_expanded {
                        for child in group.children {
                            flat.push(UserFlatEntry::Process {
                                pid: child.pid,
                                name: child.name,
                                icon_exe_path: child.icon_exe_path,
                                cpu_percent: child.cpu_percent,
                                memory_bytes: child.memory_bytes,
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
    pub fn toggle_expand_user_group(&mut self, session_id: u32, group_key: Arc<str>) {
        let key = (session_id, group_key);
        if !self.expanded_user_groups.remove(&key) {
            self.expanded_user_groups.insert(key);
        }
        self.users_expanded_rev = self.users_expanded_rev.wrapping_add(1);
    }

    #[inline(never)]
    pub(crate) fn draw_users_tab(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        let first_build = self.user_cache_key.is_none();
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
            // Auto-expand only on the first render of a visit; later live
            // samples must respect a user-collapsed (empty) expansion set.
            if first_build
                && self.expanded_sessions.is_empty()
                && let Some(first) = self
                    .cached_users
                    .iter()
                    .find(|u| u.state == SessionState::Active)
                    .or_else(|| self.cached_users.first())
            {
                self.expanded_sessions.insert(first.session_id);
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
            self.users_flat_rows = build_users_flat_rows(
                &self.cached_users,
                &self.expanded_sessions,
                &self.expanded_user_groups,
                state,
            );
            self.users_flat_key = Some((
                state.view_rev,
                self.sessions.len(),
                self.users_expanded_rev,
                state.search_query.clone(),
            ));
        }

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
        {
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
            let s1 = if is_en { " sessions" } else { " 个会话" };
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
                Rect::new(ax + a_w, hy, (r.x + r.w - 40.0 - (ax + a_w)).max(60.0), hh),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_2,
            );
        }

        // ── 2. Column Header with Rolling System Totals (`Users.tsx` lines 54–62) ──
        let pad_x = 26.0;
        let content_x = body.x + pad_x;
        let content_w = (body.w - pad_x * 2.0).max(160.0);
        let compact = content_w < 560.0;
        let act_w = if compact {
            0.0
        } else if is_en {
            168.0
        } else {
            132.0
        };
        let cpu_w = if compact { 0.0 } else { 104.0 };
        let mem_w = if compact { 104.0 } else { 116.0 };
        let user_w = (content_w - cpu_w - mem_w - act_w).max(140.0);
        let cpu_x = content_x + user_w;
        let mem_x = cpu_x + cpu_w;
        let act_x = mem_x + mem_w;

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

        let (sys_cpu, sys_mem_b) = state.latest.as_ref().map_or((0.0_f32, 0_u64), |snap| {
            (
                snap.summary.cpu_rate().unwrap_or(0.0),
                snap.summary.memory_used_bytes,
            )
        });
        if !compact {
            // CPU rolling total + label
            label_buf.clear();
            let _ = write!(label_buf, "{:.0}%", Fixed::new(sys_cpu as f64));
            let (cn, cu) = split_num_unit(&label_buf);
            let cu_w = self.painter.measure_text_width(cu, FontStyle::Small);
            let c_right = cpu_x + cpu_w - 8.0;
            self.draw_rolling_text(
                0,
                cn,
                Rect::new(
                    cpu_x,
                    hdr_y + 2.0,
                    (c_right - cu_w - 2.0 - cpu_x).max(24.0),
                    24.0,
                ),
                FontStyle::SubFigure,
                TextAlign::Right,
                &t.text_1,
            );
            self.painter.draw_text(
                cu,
                Rect::new(c_right - cu_w, hdr_y + 7.0, cu_w + 2.0, 16.0),
                FontStyle::Small,
                TextAlign::Right,
                &fade_color(t.text_1, 0.70),
            );
            self.painter.draw_text(
                "CPU",
                Rect::new(cpu_x, hdr_y + hdr_h - 20.0, cpu_w - 8.0, 16.0),
                FontStyle::Small,
                TextAlign::Right,
                &t.text_3,
            );
        }
        {
            // Memory rolling total + label
            label_buf.clear();
            write_mem_unit(&mut label_buf, sys_mem_b, self.byte_unit);
            let (mn, mu) = split_num_unit(&label_buf);
            let mu_w = if mu.is_empty() {
                0.0
            } else {
                self.painter.measure_text_width(mu, FontStyle::Small) + 3.0
            };
            let m_right = mem_x + mem_w - 8.0;
            self.draw_rolling_text(
                1,
                mn,
                Rect::new(mem_x, hdr_y + 2.0, (m_right - mu_w - mem_x).max(24.0), 24.0),
                FontStyle::SubFigure,
                TextAlign::Right,
                &t.text_1,
            );
            if !mu.is_empty() {
                self.painter.draw_text(
                    mu,
                    Rect::new(m_right - mu_w + 2.0, hdr_y + 7.0, mu_w, 16.0),
                    FontStyle::Small,
                    TextAlign::Right,
                    &fade_color(t.text_1, 0.70),
                );
            }
            self.painter.draw_text(
                us.col_memory,
                Rect::new(mem_x, hdr_y + hdr_h - 20.0, mem_w - 8.0, 16.0),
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
        let mut total_h = 0.0_f32;
        for entry in &flat {
            total_h += match entry {
                UserFlatEntry::Session { .. } => SESSION_H,
                _ => CHILD_H,
            };
        }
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
        let sess_anim = self.users_expand_anim.clamp(0.0, 1.0);
        let sess_anim_sid = if sess_anim < 0.998 {
            self.users_expand_session
        } else {
            None
        };
        let grp_anim = self.users_group_expand_anim.clamp(0.0, 1.0);
        let grp_anim_target = if grp_anim < 0.998 {
            self.users_group_expand_sid
                .map(|sid| (sid, self.users_group_expand_hash))
        } else {
            None
        };

        // Helper: effective height for each flat row during expand animations
        let row_height_for =
            |entry: &UserFlatEntry, cur_sid: Option<u32>, cur_grp_animating: bool| -> f32 {
                match entry {
                    UserFlatEntry::Session { .. } => SESSION_H,
                    UserFlatEntry::ProcessGroup { .. } => {
                        if cur_sid.is_some() && cur_sid == sess_anim_sid {
                            CHILD_H * sess_anim
                        } else {
                            CHILD_H
                        }
                    }
                    UserFlatEntry::Process { in_group, .. } => {
                        let mut h = CHILD_H;
                        if cur_sid.is_some() && cur_sid == sess_anim_sid {
                            h *= sess_anim;
                        }
                        if *in_group && cur_grp_animating {
                            h *= grp_anim;
                        }
                        h
                    }
                }
            };

        // First pass: draw one seamless rounded container per expanded session group (`Users.tsx` `rounded-2xl bg-fill/45`)
        {
            let mut scan_y = list_top - scroll_off;
            let mut i = 0;
            while i < flat.len() {
                if let UserFlatEntry::Session {
                    idx,
                    expanded: true,
                } = &flat[i]
                {
                    let sid = rows.get(*idx).map(|u| u.session_id);
                    let group_start_y = scan_y;
                    scan_y += SESSION_H;
                    i += 1;
                    let mut cur_grp_animating = false;
                    while i < flat.len() && !matches!(flat[i], UserFlatEntry::Session { .. }) {
                        if let UserFlatEntry::ProcessGroup {
                            session_id,
                            group_key,
                            ..
                        } = &flat[i]
                        {
                            cur_grp_animating =
                                grp_anim_target == Some((*session_id, Self::fnv1a_str(group_key)));
                        }
                        scan_y += row_height_for(&flat[i], sid, cur_grp_animating);
                        i += 1;
                    }
                    let group_h = (scan_y - group_start_y) + 6.0;
                    if group_start_y + group_h >= list_vp.y - 4.0
                        && group_start_y <= list_vp.y + list_vp.h + 4.0
                    {
                        self.painter.fill_rounded_rect(
                            Rect::new(content_x - 10.0, group_start_y, content_w + 20.0, group_h),
                            14.0,
                            &expanded_bg,
                        );
                    }
                } else {
                    scan_y += match &flat[i] {
                        UserFlatEntry::Session { .. } => SESSION_H,
                        _ => CHILD_H,
                    };
                    i += 1;
                }
            }
        }

        let mut cur_y = list_top - scroll_off;
        let mut cur_sid: Option<u32> = None;
        let mut cur_grp_animating = false;

        for (disp_i, entry) in flat.iter().enumerate() {
            if let UserFlatEntry::Session { idx, .. } = entry {
                cur_sid = rows.get(*idx).map(|u| u.session_id);
                cur_grp_animating = false;
            } else if let UserFlatEntry::ProcessGroup {
                session_id,
                group_key,
                ..
            } = entry
            {
                cur_grp_animating =
                    grp_anim_target == Some((*session_id, Self::fnv1a_str(group_key)));
            }
            let row_h = row_height_for(entry, cur_sid, cur_grp_animating);
            let ry = cur_y;
            cur_y += row_h;
            if row_h < 1.0 || ry + row_h < list_vp.y - 4.0 || ry > list_vp.y + list_vp.h + 4.0 {
                continue;
            }
            let rr = Rect::new(content_x - 8.0, ry, content_w + 16.0, row_h);
            let hovered = !self.any_overlay_open()
                && !self.col_menu_open
                && rr.contains(self.hover_pos.0, self.hover_pos.1);

            match entry {
                UserFlatEntry::Session { idx, expanded } => {
                    let Some(u) = rows.get(*idx) else {
                        continue;
                    };
                    let is_active = u.state == SessionState::Active;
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
                    let chev_t = if *expanded {
                        if sess_anim_sid == Some(u.session_id) {
                            sess_anim
                        } else {
                            1.0
                        }
                    } else {
                        0.0
                    };
                    widgets::draw_chevron_t(
                        &self.painter,
                        Rect::new(chev_box.x + 2.0, chev_box.y + 2.0, 16.0, 16.0),
                        chev_t,
                        if *expanded || hovered {
                            t.text_1
                        } else {
                            t.text_3
                        },
                    );
                    self.push_hit(
                        Rect::new(content_x, ry, user_w + cpu_w + mem_w, row_h),
                        UiAction::ToggleExpandSession(u.session_id),
                    );

                    // 36px circular user avatar matching `Users.tsx`
                    let av_cy = ry + row_h * 0.5;
                    let av_r = 18.0;
                    let initial_col = match u.state {
                        SessionState::Active => {
                            self.painter.fill_circle(avatar_cx, av_cy, av_r, &t.ink);
                            t.ink_inv
                        }
                        SessionState::Connected | SessionState::Idle => {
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
                    let info_w = (content_x + user_w - info_x - 8.0).max(48.0);
                    let uname = if u.domain.is_empty() {
                        u.username.as_str()
                    } else {
                        format_text(
                            &mut self.fmt_buf,
                            format_args!("{}\\{}", u.domain, u.username),
                        )
                    };
                    label_buf.clear();
                    let _ = write!(label_buf, "{} {}", u.process_count, us.proc_count_suffix);
                    let pill_w = (self
                        .painter
                        .measure_text_width(&label_buf, FontStyle::Small)
                        + 12.0)
                        .max(42.0);
                    let uname_w = self
                        .painter
                        .measure_text_width(uname, FontStyle::BodyMedium)
                        .min((info_w - pill_w - 8.0).max(40.0));
                    self.painter.draw_text(
                        uname,
                        Rect::new(info_x, ry + 17.0, uname_w + 4.0, 20.0),
                        FontStyle::BodyMedium,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    let pill_x = info_x + uname_w + 8.0;
                    if pill_x + pill_w <= info_x + info_w + 4.0 {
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
                    if !u.session_name.is_empty() {
                        let _ = write!(label_buf, "{} · {}", u.session_name, st_label);
                    } else {
                        label_buf.push_str(st_label);
                    }
                    self.painter.draw_text(
                        &label_buf,
                        Rect::new(info_x, ry + 39.0, info_w, 16.0),
                        FontStyle::Small,
                        TextAlign::Left,
                        &t.text_3,
                    );

                    // Metric cells (`CPU`, `Memory`) with Cobalt `--peak` on active session (`Users.tsx`)
                    if !compact {
                        let cpu_quiet = u.cpu_percent < 0.05;
                        let cpu_col = if cpu_quiet {
                            t.text_3
                        } else if is_active {
                            t.accent
                        } else {
                            t.text_1
                        };
                        let cpu_txt = if cpu_quiet {
                            "–"
                        } else {
                            format_text(
                                &mut self.fmt_buf,
                                format_args!("{:.1}%", Fixed::new(u.cpu_percent)),
                            )
                        };
                        self.painter.draw_text(
                            cpu_txt,
                            Rect::new(cpu_x, ry, (cpu_w - 8.0).max(20.0), row_h),
                            FontStyle::Mono,
                            TextAlign::Right,
                            &cpu_col,
                        );
                    }
                    {
                        let mem_quiet = u.memory_bytes < 1024 * 1024;
                        let mem_col = if mem_quiet {
                            t.text_3
                        } else if is_active {
                            t.accent
                        } else {
                            t.text_1
                        };
                        let mem_txt = if mem_quiet {
                            "–"
                        } else {
                            format_mem_unit_into(&mut self.fmt_buf, u.memory_bytes, self.byte_unit)
                        };
                        self.painter.draw_text(
                            mem_txt,
                            Rect::new(mem_x, ry, (mem_w - 8.0).max(20.0), row_h),
                            FontStyle::Mono,
                            TextAlign::Right,
                            &mem_col,
                        );
                    }

                    // Right action column: "Current user" for active, soft pills for other sessions
                    if !compact {
                        if is_active {
                            self.painter.draw_text(
                                if is_en { "This is you" } else { "当前用户" },
                                Rect::new(act_x, ry, act_w - 4.0, row_h),
                                FontStyle::Small,
                                TextAlign::Right,
                                &t.text_3,
                            );
                        } else {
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
                                &t.danger,
                            );
                            self.push_hit(logoff_r, UiAction::RequestLogoffSession(u.session_id));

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
                                    &t.text_1,
                                );
                                self.push_hit(disc_r, UiAction::DisconnectSession(u.session_id));
                            }
                        }
                    }

                    let title_start = self.context_titles.len();
                    let _ = write!(self.context_titles, "{} · S{}", u.username, u.session_id);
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
                    expanded,
                    cpu_percent,
                    memory_bytes,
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
                    let grp_chev_t = if *expanded {
                        if cur_grp_animating { grp_anim } else { 1.0 }
                    } else {
                        0.0
                    };
                    widgets::draw_chevron_t(
                        &self.painter,
                        chev_r,
                        grp_chev_t,
                        if hovered { t.text_1 } else { t.text_3 },
                    );
                    self.push_hit(
                        Rect::new(content_x + 40.0, ry, (content_w - 40.0).max(40.0), row_h),
                        UiAction::ToggleExpandUserGroup(*session_id, Arc::clone(group_key)),
                    );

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

                    if !compact {
                        let cpu_quiet = *cpu_percent < 0.05;
                        self.painter.draw_text(
                            if cpu_quiet {
                                "–"
                            } else {
                                format_text(
                                    &mut self.fmt_buf,
                                    format_args!("{:.1}%", Fixed::new(*cpu_percent)),
                                )
                            },
                            Rect::new(cpu_x, ry, (cpu_w - 8.0).max(20.0), row_h),
                            FontStyle::Mono,
                            TextAlign::Right,
                            &if cpu_quiet { t.text_3 } else { t.text_2 },
                        );
                    }
                    let mem_quiet = *memory_bytes < 512 * 1024;
                    self.painter.draw_text(
                        if mem_quiet {
                            "–"
                        } else {
                            format_mem_unit_into(&mut self.fmt_buf, *memory_bytes, self.byte_unit)
                        },
                        Rect::new(mem_x, ry, (mem_w - 8.0).max(20.0), row_h),
                        FontStyle::Mono,
                        TextAlign::Right,
                        &if mem_quiet { t.text_3 } else { t.text_2 },
                    );
                }
                UserFlatEntry::Process {
                    pid,
                    name,
                    icon_exe_path,
                    cpu_percent,
                    memory_bytes,
                    in_group,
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
                    self.push_hit(
                        Rect::new(content_x + 40.0, ry, (content_w - 40.0).max(40.0), row_h),
                        UiAction::OpenProInspectorPid(*pid),
                    );

                    if !compact {
                        let cpu_quiet = *cpu_percent < 0.05;
                        self.painter.draw_text(
                            if cpu_quiet {
                                "–"
                            } else {
                                format_text(
                                    &mut self.fmt_buf,
                                    format_args!("{:.1}%", Fixed::new(*cpu_percent)),
                                )
                            },
                            Rect::new(cpu_x, ry, (cpu_w - 8.0).max(20.0), row_h),
                            FontStyle::Mono,
                            TextAlign::Right,
                            &if cpu_quiet { t.text_3 } else { t.text_2 },
                        );
                    }
                    let mem_quiet = *memory_bytes < 512 * 1024;
                    self.painter.draw_text(
                        if mem_quiet {
                            "–"
                        } else {
                            format_mem_unit_into(&mut self.fmt_buf, *memory_bytes, self.byte_unit)
                        },
                        Rect::new(mem_x, ry, (mem_w - 8.0).max(20.0), row_h),
                        FontStyle::Mono,
                        TextAlign::Right,
                        &if mem_quiet { t.text_3 } else { t.text_2 },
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
        self.label_buf = label_buf;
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
