//! User sessions tab with expandable per-session process breakdown.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::sync::Arc;

use crate::components::table::{self, InlineAction, StaticCol};
use crate::components::widgets;
use crate::painter::{FontStyle, Rect, TextAlign};
use crate::*;
use velt_core::SessionState;
use velt_state::{AppState, UserSessionRow};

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
        flat.push(UserFlatEntry::Session {
            idx,
            expanded,
            badge_num: idx + 1,
        });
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
            if self.expanded_sessions.is_empty()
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
        let is_en = velt_core::i18n::current_lang() == velt_core::i18n::ResolvedLang::EnUs;
        let right_meta = format_text(
            &mut label_buf,
            format_args!("WTS API · {} {}", rows.len(), us.sessions_suffix),
        );
        let body = self.draw_page_header(r, us.title, us.subtitle, right_meta);

        let hdr = Rect::new(body.x + 20.0, body.y + 4.0, body.w - 40.0, COLHDR_H - 4.0);
        let act_w = if is_en { 148.0 } else { 96.0 };
        let [user_w, sess_w, st_w, cpu_w, mem_w] = crate::shell_layout::table_columns(
            hdr.w,
            [140., 108., 94., 82., 102.],
            [110., 50., 56., 58., 76.],
            0,
            act_w,
        );

        table::draw_static_headers(
            &self.painter,
            &t,
            hdr,
            &[
                StaticCol {
                    label: us.col_user,
                    width: user_w,
                    align: TextAlign::Left,
                    mono: false,
                },
                StaticCol {
                    label: us.col_session,
                    width: sess_w,
                    align: TextAlign::Center,
                    mono: false,
                },
                StaticCol {
                    label: us.col_status,
                    width: st_w,
                    align: TextAlign::Center,
                    mono: false,
                },
                StaticCol {
                    label: "CPU",
                    width: cpu_w,
                    align: TextAlign::Right,
                    mono: false,
                },
                StaticCol {
                    label: us.col_memory,
                    width: mem_w,
                    align: TextAlign::Right,
                    mono: false,
                },
                StaticCol {
                    label: us.col_actions,
                    width: act_w,
                    align: TextAlign::Center,
                    mono: false,
                },
            ],
        );

        let vis = self.begin_virtual_table(body, body.y + COLHDR_H, flat.len());
        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(self.list_scroll.viewport);

        for (disp_i, entry) in flat.iter().enumerate().skip(vis.first).take(vis.count) {
            let Some(rr) = vis.row_rect(body, disp_i) else {
                continue;
            };
            let hovered = !self.any_overlay_open()
                && !self.col_menu_open
                && rr.contains(self.hover_pos.0, self.hover_pos.1);

            match entry {
                UserFlatEntry::Session {
                    idx,
                    expanded,
                    badge_num,
                } => {
                    let Some(u) = rows.get(*idx) else {
                        continue;
                    };
                    table::draw_row_shell(
                        &self.painter,
                        &t,
                        rr,
                        self.is_context_session(u.session_id),
                        hovered,
                    );
                    let chev_r = Rect::new(rr.x + 8.0, rr.y + (rr.h - 16.0) * 0.5, 16.0, 16.0);
                    widgets::draw_chevron(&self.painter, chev_r, *expanded, t.text_3);
                    self.push_hit(
                        Rect::new(rr.x + 4.0, rr.y, user_w, rr.h),
                        UiAction::ToggleExpandSession(u.session_id),
                    );

                    let badge_r = Rect::new(rr.x + 28.0, rr.y + (rr.h - 22.0) * 0.5, 22.0, 22.0);
                    widgets::draw_card_frame(&self.painter, badge_r, 5.0, t.subtle, t.border);
                    let badge_lbl = format_text(&mut self.fmt_buf, format_args!("U{badge_num}"));
                    self.painter.draw_text(
                        badge_lbl,
                        badge_r,
                        FontStyle::SmallMono,
                        TextAlign::Center,
                        &t.text_1,
                    );

                    let uname_x = badge_r.x + badge_r.w + 8.0;
                    let uname_avail = (rr.x + 10.0 + user_w - uname_x - 8.0).max(40.0);
                    let uname = if u.domain.is_empty() {
                        u.username.as_str()
                    } else {
                        format_text(
                            &mut self.fmt_buf,
                            format_args!("{}\\{}", u.domain, u.username),
                        )
                    };
                    let uname_w = self
                        .painter
                        .measure_text_width(uname, FontStyle::BodyMedium)
                        .min(uname_avail);
                    self.painter.draw_text(
                        uname,
                        Rect::new(uname_x, rr.y, uname_w + 4.0, rr.h),
                        FontStyle::BodyMedium,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    let cnt_x = uname_x + uname_w + 8.0;
                    let cnt_w = (rr.x + 10.0 + user_w - cnt_x - 4.0).max(0.0);
                    if cnt_w >= 40.0 {
                        let cnt_str = format_text(
                            &mut label_buf,
                            format_args!("({} {})", u.process_count, us.proc_count_suffix),
                        );
                        self.painter.draw_text(
                            cnt_str,
                            Rect::new(cnt_x, rr.y, cnt_w, rr.h),
                            FontStyle::Small,
                            TextAlign::Left,
                            &t.text_3,
                        );
                    }

                    let mut vx = rr.x + 10.0 + user_w;
                    let sname = if u.session_name.is_empty() {
                        format_text(&mut self.fmt_buf, format_args!("S{}", u.session_id))
                    } else {
                        u.session_name.as_str()
                    };
                    self.painter.draw_text(
                        sname,
                        Rect::new(vx, rr.y, sess_w, rr.h),
                        FontStyle::SmallMono,
                        TextAlign::Center,
                        &t.text_2,
                    );
                    vx += sess_w;

                    let (st_label, st_col) = match u.state {
                        SessionState::Active => (us.state_active, t.success),
                        SessionState::Connected => (us.state_connected, t.text_2),
                        SessionState::Disconnected => (us.state_disconnected, t.text_3),
                        SessionState::Idle => (us.state_idle, t.text_3),
                        SessionState::Listen => (us.state_listen, t.text_3),
                        SessionState::Other(_) => (us.state_other, t.text_3),
                    };
                    self.painter.draw_text(
                        st_label,
                        Rect::new(vx, rr.y, st_w, rr.h),
                        FontStyle::Small,
                        TextAlign::Center,
                        &st_col,
                    );
                    vx += st_w;

                    self.painter.draw_text(
                        format_text(
                            &mut self.fmt_buf,
                            format_args!("{:.1}%", Fixed::new(u.cpu_percent)),
                        ),
                        Rect::new(vx, rr.y, (cpu_w - 8.0).max(20.0), rr.h),
                        FontStyle::Mono,
                        TextAlign::Right,
                        &t.text_1,
                    );
                    vx += cpu_w;

                    self.painter.draw_text(
                        format_mem_unit_into(&mut self.fmt_buf, u.memory_bytes, self.byte_unit),
                        Rect::new(vx, rr.y, (mem_w - 8.0).max(20.0), rr.h),
                        FontStyle::Mono,
                        TextAlign::Right,
                        &t.text_1,
                    );
                    vx += mem_w;

                    let actions: [InlineAction<'static>; 2] = [
                        InlineAction {
                            label: us.btn_disconnect,
                            width: if is_en { 68.0 } else { 34.0 },
                            danger: false,
                            enabled: true,
                        },
                        InlineAction {
                            label: us.btn_logoff,
                            width: if is_en { 58.0 } else { 34.0 },
                            danger: true,
                            enabled: true,
                        },
                    ];
                    let session_id = u.session_id;
                    table::draw_inline_actions(
                        &self.painter,
                        &t,
                        &mut self.hit_regions,
                        vx,
                        act_w,
                        rr,
                        6.0,
                        &actions,
                        &mut |i| {
                            Some(if i == 0 {
                                UiAction::DisconnectSession(session_id)
                            } else {
                                UiAction::RequestLogoffSession(session_id)
                            })
                        },
                    );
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
                    if hovered {
                        self.painter.fill_rounded_rect(rr, 6.0, &t.hover);
                    }
                    let chev_r = Rect::new(rr.x + 34.0, rr.y + (rr.h - 16.0) * 0.5, 16.0, 16.0);
                    widgets::draw_chevron(
                        &self.painter,
                        chev_r,
                        *expanded,
                        if hovered { t.text_1 } else { t.text_3 },
                    );
                    self.push_hit(
                        Rect::new(rr.x + 28.0, rr.y, (rr.w - 28.0).max(40.0), rr.h),
                        UiAction::ToggleExpandUserGroup(*session_id, Arc::clone(group_key)),
                    );

                    let icon_r = Rect::new(rr.x + 52.0, rr.y + (rr.h - 16.0) * 0.5, 16.0, 16.0);
                    self.draw_process_icon(icon_exe_path, icon_r);

                    let name_x = icon_r.x + icon_r.w + 6.0;
                    let cnt_str = format_text(&mut label_buf, format_args!("{count}"));
                    let badge_w = (self
                        .painter
                        .measure_text_width(cnt_str, FontStyle::SmallMono)
                        + 12.0)
                        .max(22.0);
                    let name_avail = (rr.x + 10.0 + user_w - name_x - badge_w - 12.0).max(40.0);
                    let name_w = self
                        .painter
                        .measure_text_width(name, FontStyle::Body)
                        .min(name_avail);
                    self.painter.draw_text(
                        name,
                        Rect::new(name_x, rr.y, name_w + 2.0, rr.h),
                        FontStyle::Body,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    let badge_x = name_x + name_w + 8.0;
                    if badge_x + badge_w <= rr.x + 10.0 + user_w - 4.0 {
                        let badge_r = Rect::new(badge_x, rr.y + (rr.h - 18.0) * 0.5, badge_w, 18.0);
                        widgets::draw_card_frame(&self.painter, badge_r, 9.0, t.subtle, t.border);
                        self.painter.draw_text(
                            cnt_str,
                            badge_r,
                            FontStyle::SmallMono,
                            TextAlign::Center,
                            &t.text_2,
                        );
                    }

                    let cpu_x = rr.x + 10.0 + user_w + sess_w + st_w;
                    self.painter.draw_text(
                        format_text(
                            &mut self.fmt_buf,
                            format_args!("{:.1}%", Fixed::new(*cpu_percent)),
                        ),
                        Rect::new(cpu_x, rr.y, (cpu_w - 8.0).max(20.0), rr.h),
                        FontStyle::Mono,
                        TextAlign::Right,
                        &t.text_2,
                    );
                    let mem_x = cpu_x + cpu_w;
                    self.painter.draw_text(
                        format_mem_unit_into(&mut self.fmt_buf, *memory_bytes, self.byte_unit),
                        Rect::new(mem_x, rr.y, (mem_w - 8.0).max(20.0), rr.h),
                        FontStyle::Mono,
                        TextAlign::Right,
                        &t.text_2,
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
                    if hovered {
                        self.painter.fill_rounded_rect(rr, 6.0, &t.hover);
                    }
                    let (tree_x, icon_x, name_x, name_w_pad, name_style, name_color) = if *in_group
                    {
                        (
                            rr.x + 52.0,
                            rr.x + 70.0,
                            rr.x + 92.0,
                            90.0,
                            FontStyle::Small,
                            &t.text_2,
                        )
                    } else {
                        (
                            rr.x + 34.0,
                            rr.x + 52.0,
                            rr.x + 74.0,
                            72.0,
                            FontStyle::Body,
                            &t.text_1,
                        )
                    };
                    self.painter.draw_text(
                        "└",
                        Rect::new(tree_x, rr.y, 16.0, rr.h),
                        FontStyle::SmallMono,
                        TextAlign::Center,
                        &t.text_3,
                    );
                    let icon_r = Rect::new(icon_x, rr.y + (rr.h - 16.0) * 0.5, 16.0, 16.0);
                    self.draw_process_icon(icon_exe_path, icon_r);
                    self.painter.draw_text(
                        name,
                        Rect::new(name_x, rr.y, (user_w - name_w_pad).max(40.0), rr.h),
                        name_style,
                        TextAlign::Left,
                        name_color,
                    );
                    let vx = rr.x + 10.0 + user_w + sess_w;
                    let pid_str = format_text(&mut self.fmt_buf, format_args!("PID {pid}"));
                    self.painter.draw_text(
                        pid_str,
                        Rect::new(vx, rr.y, st_w, rr.h),
                        FontStyle::SmallMono,
                        TextAlign::Center,
                        &t.text_3,
                    );
                    let cpu_x = vx + st_w;
                    self.painter.draw_text(
                        format_text(
                            &mut self.fmt_buf,
                            format_args!("{:.1}%", Fixed::new(*cpu_percent)),
                        ),
                        Rect::new(cpu_x, rr.y, (cpu_w - 8.0).max(20.0), rr.h),
                        FontStyle::Mono,
                        TextAlign::Right,
                        &t.text_2,
                    );
                    let mem_x = cpu_x + cpu_w;
                    self.painter.draw_text(
                        format_mem_unit_into(&mut self.fmt_buf, *memory_bytes, self.byte_unit),
                        Rect::new(mem_x, rr.y, (mem_w - 8.0).max(20.0), rr.h),
                        FontStyle::Mono,
                        TextAlign::Right,
                        &t.text_2,
                    );
                }
            }
        }
        drop(_clip);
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
