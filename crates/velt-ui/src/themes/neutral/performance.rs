//! Neutral "Performance" page (prototype `src/neutral/Performance.tsx`):
//! one large neutral graph card with clickable hardware tabs, then detail /
//! "who's using it" cards and the 30-day heatmap.

use std::fmt::Write as _;

use crate::painter::{Rect, TextAlign};
use crate::themes::neutral::state::ease;
use crate::themes::neutral::tokens::RADIUS_CARD;
use crate::themes::shared::graph;
use crate::themes::shared::kit::{self, NSM, NSM_SEMI, SMALL, alpha, tr};
use crate::themes::shared::pages::performance as fl_perf;
use crate::{PerfMetric, UiAction, VeltUi, format_rate_unit_into};
use velt_state::AppState;

fn metric_list(state: &AppState) -> ([PerfMetric; 7], usize) {
    let mut list = [PerfMetric::Cpu; 7];
    let base = [
        PerfMetric::Cpu,
        PerfMetric::Memory,
        PerfMetric::Gpu,
        PerfMetric::Disk,
        PerfMetric::Network,
    ];
    let mut n = 0usize;
    for m in base {
        list[n] = m;
        n += 1;
    }
    if state
        .latest
        .as_ref()
        .is_some_and(|s| !s.summary.npus.is_empty())
    {
        list[n] = PerfMetric::Npu;
        n += 1;
    }
    list[n] = PerfMetric::History;
    n += 1;
    (list, n)
}

fn metric_name(m: PerfMetric) -> &'static str {
    match m {
        PerfMetric::Cpu => "CPU",
        PerfMetric::Memory => tr("内存", "Memory"),
        PerfMetric::Gpu => "GPU",
        PerfMetric::Disk => tr("磁盘", "Disk"),
        PerfMetric::Network => tr("网络", "Network"),
        PerfMetric::Npu => "NPU",
        PerfMetric::History => tr("历史记录", "History"),
    }
}

fn write_model(state: &AppState, m: PerfMetric, out: &mut kit::StackFmt<96>) {
    out.clear();
    let snap = state.latest.as_ref().map(|s| &s.summary);
    match m {
        PerfMetric::Cpu => {
            if let Some(s) = snap.filter(|s| !s.cpu_name.is_empty()) {
                let _ = write!(out, "{}", s.cpu_name);
            } else {
                let _ = write!(out, "{}", tr("处理器", "Processor"));
            }
        }
        PerfMetric::Memory => {
            let gb = snap
                .map(|s| s.memory_total_bytes as f64 / 1_073_741_824.0)
                .unwrap_or(0.0);
            let _ = write!(out, "{gb:.0} GB DDR5");
        }
        PerfMetric::Gpu => {
            if let Some(s) = snap.filter(|s| !s.gpu_name.is_empty()) {
                let _ = write!(out, "{}", s.gpu_name);
            } else {
                let _ = write!(out, "GPU");
            }
        }
        PerfMetric::Disk => {
            let n = snap.map(|s| s.disks.len().max(1)).unwrap_or(1);
            if kit::is_en() {
                let _ = write!(out, "{n} disks");
            } else {
                let _ = write!(out, "{n} 块磁盘");
            }
        }
        PerfMetric::Network => {
            if let Some(s) = snap.filter(|s| !s.net_adapter_name.is_empty()) {
                let _ = write!(out, "{}", s.net_adapter_name);
            } else {
                let _ = write!(out, "{}", tr("以太网", "Ethernet"));
            }
        }
        PerfMetric::Npu => {
            if let Some(n) = state
                .latest
                .as_ref()
                .and_then(|s| state.active_npu(&s.summary))
            {
                let _ = write!(out, "{}", n.name);
            } else {
                let _ = write!(out, "NPU");
            }
        }
        _ => {}
    }
}

fn format_total(
    ui: &VeltUi,
    state: &AppState,
    m: PerfMetric,
    out: &mut kit::StackFmt<96>,
    buf: &mut String,
) {
    out.clear();
    let Some(snap) = &state.latest else {
        let _ = write!(out, "—");
        return;
    };
    let s = &snap.summary;
    match m {
        PerfMetric::Cpu => {
            if let Some(c) = s.cpu_rate() {
                let _ = write!(out, "{c:.1}%");
            } else {
                let _ = write!(out, "—");
            }
        }
        PerfMetric::Memory => {
            let gb = s.memory_total_bytes as f64 / 1_073_741_824.0;
            let _ = write!(out, "{gb:.1} GB");
        }
        PerfMetric::Gpu => {
            let _ = write!(out, "{:.1}%", s.gpu_utilization_percent);
        }
        PerfMetric::Disk => {
            let r = format_rate_unit_into(buf, s.disk_total_bytes_per_sec, ui.byte_unit);
            let _ = write!(out, "{r}");
        }
        PerfMetric::Network => {
            let (rx, tx) = s.network_rates().unwrap_or((0, 0));
            let r = format_rate_unit_into(buf, rx.saturating_add(tx), ui.byte_unit);
            let _ = write!(out, "{r}");
        }
        PerfMetric::Npu => {
            if let Some(n) = state.active_npu(s) {
                let _ = write!(out, "{:.1}%", n.utilization_percent);
            } else {
                let _ = write!(out, "—");
            }
        }
        _ => {
            let _ = write!(out, "—");
        }
    }
}

struct Series {
    buf: [f32; 60],
    len: usize,
    max: f32,
    dashed: [f32; 60],
    dashed_on: bool,
}

fn collect_series(state: &AppState, m: PerfMetric) -> Series {
    let mut out = Series {
        buf: [0.0; 60],
        len: 0,
        max: 100.0,
        dashed: [0.0; 60],
        dashed_on: false,
    };
    match m {
        PerfMetric::Cpu => {
            out.len = state.cpu_history.copy_values(&mut out.buf).len();
        }
        PerfMetric::Memory => {
            out.len = state.mem_history.copy_values(&mut out.buf).len();
        }
        PerfMetric::Disk => {
            out.len = state.disk_active_history.copy_values(&mut out.buf).len();
        }
        PerfMetric::Network => {
            if let Some(h) = state.active_net_history() {
                out.len = h.rx.copy_values(&mut out.buf).len();
                let _ = h.tx.copy_values(&mut out.dashed);
                out.dashed_on = true;
                let mut peak = 4.0_f32;
                for &x in out.buf[..out.len]
                    .iter()
                    .chain(out.dashed[..out.len].iter())
                {
                    if x.is_finite() && x > peak {
                        peak = x;
                    }
                }
                out.max = (peak * 1.1).ceil().max(4.0);
            }
        }
        PerfMetric::Gpu => {
            out.len = state.active_gpu_history().copy_values(&mut out.buf).len();
        }
        PerfMetric::Npu => {
            out.len = state.active_npu_history().copy_values(&mut out.buf).len();
        }
        _ => {}
    }
    out
}

fn dash_hint(m: PerfMetric) -> Option<&'static str> {
    match m {
        PerfMetric::Cpu => Some(tr("虚线为内核态占比", "Dashed line shows kernel time")),
        PerfMetric::Disk => Some(tr("虚线为写入速率", "Dashed line shows write throughput")),
        PerfMetric::Network => Some(tr("虚线为上行速率", "Dashed line shows upload speed")),
        _ => None,
    }
}

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect) {
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let t = ui.theme;
    let has_npu = state
        .latest
        .as_ref()
        .is_some_and(|s| !s.summary.npus.is_empty());
    if ui.active_metric == PerfMetric::Npu && !has_npu {
        ui.active_metric = PerfMetric::Cpu;
    }
    let active = match ui.active_metric {
        PerfMetric::Memory
        | PerfMetric::Disk
        | PerfMetric::Network
        | PerfMetric::Gpu
        | PerfMetric::Npu
        | PerfMetric::History => ui.active_metric,
        _ => PerfMetric::Cpu,
    };
    let (metrics, metric_count) = metric_list(state);
    let mut fmt_buf = std::mem::take(&mut ui.fmt_buf);
    let mut total_buf = kit::StackFmt::<96>::new();
    let mut sfmt = kit::StackFmt::<160>::new();

    // ── Page header ─────────────────────────────────────────────────────
    let content_y = kit::page_header(ui, area, tr("性能", "Performance"), None, 36.0);
    let hist_l = tr("历史记录", "History");
    let comp_l = if ui.perf_compact {
        tr("标准视图", "Standard view")
    } else {
        tr("紧凑视图", "Compact view")
    };
    let hist_w = kit::button_width(ui, hist_l, None, false);
    let comp_w = kit::button_width(ui, comp_l, None, false);
    let right_edge = area.x + area.w - 24.0;
    let hist_r = Rect::new(right_edge - hist_w, area.y + 15.0, hist_w, 34.0);
    let comp_r = Rect::new(hist_r.x - 6.0 - comp_w, area.y + 15.0, comp_w, 34.0);
    kit::button(
        ui,
        hist_r,
        hist_l,
        None,
        kit::ButtonTone::Standard,
        false,
        active != PerfMetric::History,
        UiAction::SelectMetric(PerfMetric::History),
    );
    kit::button(
        ui,
        comp_r,
        comp_l,
        None,
        kit::ButtonTone::Standard,
        false,
        true,
        UiAction::TogglePerfCompact,
    );
    if active == PerfMetric::Network {
        let dns_l = velt_core::i18n::strings().ui_hunter.btn_flush_dns;
        let dns_w = kit::button_width(ui, dns_l, None, false);
        kit::button(
            ui,
            Rect::new(comp_r.x - 6.0 - dns_w, area.y + 15.0, dns_w, 34.0),
            dns_l,
            None,
            kit::ButtonTone::Standard,
            false,
            true,
            UiAction::FlushDnsCache,
        );
    }
    if active == PerfMetric::Gpu {
        ui.painter.draw_text(
            tr("显卡只保留最近 60 秒", "GPU keeps the last 60 seconds"),
            Rect::new(
                area.x + 24.0,
                area.y + 15.0,
                (comp_r.x - area.x - 36.0).max(40.0),
                36.0,
            ),
            NSM,
            TextAlign::Right,
            &t.text_3,
        );
    }

    let w = ui.width;
    let inner_x = area.x + 24.0;
    let inner_w = (area.w - 48.0).max(80.0);
    let top = content_y + 8.0;
    let bottom = area.y + area.h - 16.0;
    let viewport = Rect::new(inner_x, top, inner_w, (bottom - top).max(80.0));
    if active == PerfMetric::History {
        ui.fmt_buf = fmt_buf;
        let px = inner_x + 20.0;
        let pw = (inner_w - 40.0).max(80.0);
        ui.draw_history_panel(viewport, px, pw, state);
        ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
        return;
    }
    write_model(state, active, &mut total_buf);
    let compact = ui.perf_compact;

    let graph_h = if compact { 260.0_f32 } else { 418.0_f32 };
    let lower_h = 250.0_f32;
    let heat_h = 310.0_f32;
    let two_cols = w >= 1100.0 && !compact;
    let show_heat = active != PerfMetric::Gpu && !compact;
    let lower_total = if compact {
        0.0
    } else if two_cols {
        lower_h
    } else {
        lower_h * 2.0 + 16.0
    };
    let total_h = graph_h
        + if compact { 16.0 } else { 16.0 + lower_total }
        + if show_heat { 16.0 + heat_h } else { 0.0 }
        + 16.0;
    let scroll = kit::begin_scroll(ui, viewport, total_h);
    let _clip = ui.painter.push_clip(viewport);
    let mut y = top - scroll;

    // ── Graph card ──────────────────────────────────────────────────────
    let graph_card = Rect::new(inner_x, y.round(), inner_w, graph_h);
    ui.painter
        .fill_rounded_rect(graph_card, RADIUS_CARD, &t.card);
    ui.painter
        .stroke_rounded_rect(graph_card, RADIUS_CARD, 1.0, &t.card_line);

    let tab_h = 64.0_f32;
    let tab_w = graph_card.w / metric_count.max(1) as f32;
    let _tab_clip = ui.painter.push_clip(Rect::new(
        graph_card.x + 1.0,
        graph_card.y + 1.0,
        (graph_card.w - 2.0).max(1.0),
        tab_h - 1.0,
    ));
    for (i, m) in metrics[..metric_count].iter().copied().enumerate() {
        let on = m == active;
        let tr_r = Rect::new(graph_card.x + i as f32 * tab_w, graph_card.y, tab_w, tab_h);
        let hov = kit::hovered(ui, tr_r);
        let bg = if on {
            t.track
        } else if hov {
            t.subtle
        } else {
            alpha(t.subtle, 0.0)
        };
        if bg.a > 0.005 {
            // Clip fill to card top corners by modest inward radius.
            ui.painter
                .fill_rounded_rect(Rect::new(tr_r.x, tr_r.y, tr_r.w, tr_r.h), 0.0, &bg);
        }
        if i > 0 {
            ui.painter.draw_line(
                tr_r.x + 0.5,
                tr_r.y,
                tr_r.x + 0.5,
                tr_r.y + tr_r.h,
                1.0,
                &t.border,
            );
        }
        kit::draw_ellipsis(
            ui,
            metric_name(m),
            Rect::new(
                tr_r.x + 14.0,
                tr_r.y + 10.0,
                (tr_r.w - 20.0).max(24.0),
                16.0,
            ),
            SMALL,
            TextAlign::Left,
            &if on { t.text_2 } else { t.text_3 },
        );
        format_total(ui, state, m, &mut total_buf, &mut fmt_buf);
        kit::draw_ellipsis(
            ui,
            total_buf.as_str(),
            Rect::new(
                tr_r.x + 14.0,
                tr_r.y + 28.0,
                (tr_r.w - 20.0).max(24.0),
                26.0,
            ),
            crate::painter::FontStyle::FluentSection,
            TextAlign::Left,
            &t.text_1,
        );
        ui.push_hit(tr_r, UiAction::SelectMetric(m));
    }
    drop(_tab_clip);
    ui.painter.draw_line(
        graph_card.x,
        graph_card.y + tab_h + 0.5,
        graph_card.x + graph_card.w,
        graph_card.y + tab_h + 0.5,
        1.0,
        &t.border,
    );

    let body = Rect::new(
        graph_card.x + 20.0,
        graph_card.y + tab_h + 1.0 + 20.0,
        graph_card.w - 40.0,
        graph_card.h - tab_h - 41.0,
    );
    let series = collect_series(state, active);
    let vals = &series.buf[..series.len];
    let peak_val = vals.iter().copied().fold(0.0_f32, f32::max);
    let ceil_max = match active {
        PerfMetric::Cpu
        | PerfMetric::Gpu
        | PerfMetric::Memory
        | PerfMetric::Disk
        | PerfMetric::Npu => 100.0,
        PerfMetric::Network => series.max,
        _ => 100.0,
    };
    let _ = peak_val;
    // Caption row.
    ui.painter.draw_text(
        dash_hint(active).unwrap_or_else(|| tr("占用", "Usage")),
        Rect::new(body.x, body.y, body.w - 120.0, 16.0),
        SMALL,
        TextAlign::Left,
        &t.text_3,
    );
    sfmt.clear();
    match active {
        PerfMetric::Cpu | PerfMetric::Gpu | PerfMetric::Npu => {
            let _ = write!(sfmt, "{ceil_max:.1}%");
        }
        PerfMetric::Memory => {
            let gb = state
                .latest
                .as_ref()
                .map(|s| s.summary.memory_total_bytes as f64 / 1_073_741_824.0)
                .unwrap_or(0.0);
            let _ = write!(sfmt, "{gb:.1} GB");
        }
        PerfMetric::Disk | PerfMetric::Network => {
            sfmt.clear();
            let _ = write!(sfmt, "{ceil_max:.0}%");
        }
        _ => {}
    }
    let max_label_w = 120.0_f32;
    let switch_l = tr("切换设备", "Switch device");
    let device_action = fl_perf::cycle_device_action(state, active);
    let switch_w = if device_action.is_some() {
        kit::button_width(ui, switch_l, None, false)
    } else {
        0.0
    };
    if switch_w > 0.0 {
        let sr = Rect::new(body.x + body.w - switch_w, body.y - 4.0, switch_w, 26.0);
        kit::button(
            ui,
            sr,
            switch_l,
            None,
            kit::ButtonTone::Standard,
            false,
            true,
            device_action.unwrap_or(UiAction::None),
        );
    }
    ui.painter.draw_text(
        sfmt.as_str(),
        Rect::new(
            body.x + body.w - switch_w - if switch_w > 0.0 { 8.0 } else { 0.0 } - max_label_w,
            body.y,
            max_label_w,
            16.0,
        ),
        SMALL,
        TextAlign::Right,
        &t.text_3,
    );
    let graph_r = Rect::new(body.x, body.y + 24.0, body.w, (body.h - 44.0).max(80.0));
    {
        let _gclip = ui.painter.push_clip(graph_r);
        graph::draw_graph(
            ui,
            graph_r,
            vals,
            ceil_max,
            false,
            31,
            state.view_rev,
            if series.dashed_on && series.len > 0 {
                Some(&series.dashed[..series.len])
            } else {
                None
            },
        );
    }
    // Hover line + dot (chip text formatted from values).
    if graph_r.contains(ui.hover_pos.0, ui.hover_pos.1) && series.len >= 2 && ceil_max > 0.0 {
        let (mx, _) = ui.hover_pos;
        let u = ((mx - graph_r.x) / graph_r.w).clamp(0.0, 1.0);
        let idx = ((u * (series.len - 1) as f32).round() as usize).min(series.len - 1);
        let v = vals[idx];
        let px = graph_r.x + u * graph_r.w;
        let pad_y = (graph_r.h * 0.1).min(10.0);
        let usable = (graph_r.h - pad_y * 2.0).max(1.0);
        let py = graph_r.y + graph_r.h - pad_y - (v / ceil_max).clamp(0.0, 1.0) * usable;
        ui.painter
            .draw_line(px, graph_r.y, px, graph_r.y + graph_r.h, 1.0, &t.text_3);
        ui.painter.fill_circle(px, py, 4.0, &t.accent);
        sfmt.clear();
        match active {
            PerfMetric::Cpu | PerfMetric::Gpu | PerfMetric::Npu => {
                let _ = write!(sfmt, "{v:.1}%");
            }
            PerfMetric::Memory | PerfMetric::Disk => {
                let _ = write!(sfmt, "{v:.1}%");
            }
            PerfMetric::Network => {
                let _ = write!(sfmt, "{v:.1} MB/s");
            }
            _ => {
                let _ = write!(sfmt, "{v:.1}");
            }
        }
        let tw = ui.painter.measure_text_width(sfmt.as_str(), SMALL) + 16.0;
        let cx = (px - tw * 0.5).clamp(
            graph_r.x + 4.0,
            (graph_r.x + graph_r.w - tw - 4.0).max(graph_r.x + 4.0),
        );
        let chip = Rect::new(cx, graph_r.y + 8.0, tw, 24.0);
        ui.painter.draw_shadow_rounded_rect(chip, 6.0, 0.4);
        ui.painter.fill_rounded_rect(chip, 6.0, &t.raised);
        ui.painter.stroke_rounded_rect(chip, 6.0, 1.0, &t.border);
        ui.painter
            .draw_text(sfmt.as_str(), chip, SMALL, TextAlign::Center, &t.text_1);
    }
    // End labels.
    let end_y = graph_r.y + graph_r.h + 8.0;
    ui.painter.draw_text(
        tr("60 秒前", "60 s ago"),
        Rect::new(body.x, end_y, 120.0, 16.0),
        SMALL,
        TextAlign::Left,
        &t.text_3,
    );
    ui.painter.draw_text(
        tr("现在", "Now"),
        Rect::new(body.x + body.w - 120.0, end_y, 120.0, 16.0),
        SMALL,
        TextAlign::Right,
        &t.text_3,
    );
    y += graph_h + 16.0;

    // ── Lower cards with metric-change entrance animation ───────────────
    let pa = ease(ui.neutral.perf_anim.clamp(0.0, 1.0));
    let dy = ((1.0 - pa) * 12.0).round();
    if !compact {
        let lower_y = y.round() + dy;
        let users_w = 304.0_f32; // 19rem
        let (body_r, users_r) = if two_cols {
            (
                Rect::new(
                    inner_x,
                    lower_y,
                    (inner_w - users_w - 16.0).max(120.0),
                    lower_h,
                ),
                Rect::new(inner_x + inner_w - users_w, lower_y, users_w, lower_h),
            )
        } else {
            (
                Rect::new(inner_x, lower_y, inner_w, lower_h),
                Rect::new(inner_x, lower_y + lower_h + 16.0, inner_w, lower_h),
            )
        };
        for card_r in [body_r, users_r] {
            ui.painter.fill_rounded_rect(card_r, RADIUS_CARD, &t.card);
            ui.painter
                .stroke_rounded_rect(card_r, RADIUS_CARD, 1.0, &t.card_line);
        }
        // Body card.
        {
            let inner = Rect::new(
                body_r.x + 20.0,
                body_r.y + 20.0,
                body_r.w - 40.0,
                body_r.h - 40.0,
            );
            ui.painter.draw_text(
                metric_name(active),
                Rect::new(inner.x, inner.y, inner.w, 20.0),
                NSM_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            let detail_r = Rect::new(inner.x, inner.y + 28.0, inner.w, (inner.h - 28.0).max(20.0));
            fl_perf::draw_details(ui, state, active, detail_r, &mut fmt_buf);
        }
        // Users card.
        {
            let inner = Rect::new(
                users_r.x + 20.0,
                users_r.y + 20.0,
                users_r.w - 40.0,
                users_r.h - 40.0,
            );
            ui.painter.draw_text(
                tr("谁在用", "Who’s using it"),
                Rect::new(inner.x, inner.y, inner.w, 20.0),
                NSM_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            let top_r = Rect::new(inner.x, inner.y + 28.0, inner.w, (inner.h - 28.0).max(20.0));
            fl_perf::draw_top_processes(ui, state, active, top_r, &mut fmt_buf);
        }
        y += lower_total + 16.0;
    }

    // ── 30-day heatmap card ─────────────────────────────────────────────
    if show_heat {
        let heat_y = y.round() + dy;
        let heat_r = Rect::new(inner_x, heat_y, inner_w, heat_h);
        ui.painter.fill_rounded_rect(heat_r, RADIUS_CARD, &t.card);
        ui.painter
            .stroke_rounded_rect(heat_r, RADIUS_CARD, 1.0, &t.card_line);
        ui.painter.draw_text(
            tr("近 30 天", "Last 30 days"),
            Rect::new(heat_r.x + 20.0, heat_r.y + 20.0, 200.0, 20.0),
            NSM_SEMI,
            TextAlign::Left,
            &t.text_1,
        );
        let grid_area = Rect::new(heat_r.x + 20.0, heat_r.y + 52.0, heat_r.w - 40.0, 238.0);
        // Hour axis labels 00/06/12/18/24 on the left.
        let labels = ["00", "06", "12", "18", "24"];
        for (i, l) in labels.iter().enumerate() {
            let ly = grid_area.y + (grid_area.h - 14.0) * i as f32 / 4.0;
            ui.painter.draw_text(
                l,
                Rect::new(grid_area.x, ly, 22.0, 14.0),
                SMALL,
                TextAlign::Left,
                &t.text_3,
            );
        }
        let cells_x = grid_area.x + 26.0;
        let cells_w = (grid_area.w - 26.0).max(30.0);
        let gap_x = 2.0_f32;
        let gap_y = 2.0_f32;
        let col_w = ((cells_w - gap_x * 29.0) / 30.0).max(1.0);
        let cell_h = 8.0_f32;
        // Rough live load drives the synthetic grid so it stays neutral-grey and
        // lively, mirroring the prototype's simulated 30-day heat layer.
        let live = state
            .latest
            .as_ref()
            .map(|s| match active {
                PerfMetric::Cpu => s.summary.cpu_rate().unwrap_or(0.0) / 100.0,
                PerfMetric::Memory => {
                    s.summary.memory_used_bytes as f32 / s.summary.memory_total_bytes.max(1) as f32
                }
                PerfMetric::Disk => s.summary.disk_active_percent / 100.0,
                PerfMetric::Network => 0.4,
                _ => 0.4,
            })
            .unwrap_or(0.4);
        let peak_d = 20usize;
        let peak_h = 14usize;
        for d in 0..30usize {
            let x = cells_x + d as f32 * (col_w + gap_x);
            for h in 0..24usize {
                let cy = grid_area.y + h as f32 * (cell_h + gap_y);
                let cr = Rect::new(x, cy, col_w, cell_h);
                let hash = ((d.wrapping_mul(37) + h.wrapping_mul(17) + 11) % 97) as f32 / 97.0;
                let diurnal = if (8..=22).contains(&h) { 0.7 } else { 0.25 };
                let l = ((hash * 0.6 + diurnal * (0.35 + live * 0.65)) * 0.88).clamp(0.0, 0.88);
                if d == peak_d && h == peak_h {
                    ui.painter.fill_rounded_rect(cr, 2.0, &t.accent);
                } else if hash < 0.06 {
                    ui.painter.fill_rounded_rect(cr, 2.0, &t.subtle);
                } else {
                    ui.painter.fill_rounded_rect(cr, 2.0, &alpha(t.ink, l));
                }
            }
        }
    }

    drop(_clip);
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
    ui.fmt_buf = fmt_buf;
}
