//! Neutral "Performance" page (prototype `src/neutral/Performance.tsx`):
//! one large neutral graph card with clickable hardware tabs, then detail /
//! "who's using it" cards.

use std::fmt::Write as _;

use crate::painter::{Rect, TextAlign};
use crate::themes::neutral::state::ease;
use crate::themes::neutral::tokens::RADIUS_CARD;
use crate::themes::shared::graph;
use crate::themes::shared::kit::{self, NSM_SEMI, SMALL, alpha, tr};
use crate::themes::shared::pages::performance as fl_perf;
use crate::{PerfMetric, UiAction, VeltUi, format_mem_unit_into, format_rate_unit_into};
use velt_state::AppState;

fn metric_list(state: &AppState) -> ([PerfMetric; 6], usize) {
    let mut list = [PerfMetric::Cpu; 6];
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
            if s.memory_total_bytes > 0 {
                let used = format_mem_unit_into(buf, s.memory_used_bytes, ui.byte_unit);
                let pct = 100.0 * s.memory_used_bytes as f64 / s.memory_total_bytes as f64;
                let _ = write!(out, "{used} / {pct:.0}%");
            } else {
                let _ = write!(out, "—");
            }
        }
        PerfMetric::Gpu => {
            if let Some(gpu) = state.active_gpu(s).filter(|_| !s.gpu_pending) {
                let _ = write!(out, "{:.1}%", gpu.utilization_percent);
            } else {
                let _ = write!(out, "—");
            }
        }
        PerfMetric::Disk => {
            let r = fl_perf::disk_rate(state, s)
                .map_or("—", |v| format_rate_unit_into(buf, v, ui.byte_unit));
            let _ = write!(out, "{r}");
        }
        PerfMetric::Network => {
            let r = fl_perf::network_rates(state, s).map_or("—", |(rx, tx, _)| {
                format_rate_unit_into(buf, rx.saturating_add(tx), ui.byte_unit)
            });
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

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect) {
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

    let content_y = fl_perf::draw_header(ui, area, active);
    let hit_start = ui.hit_regions.len();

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
    let compact = ui.perf_compact;

    let graph_h = if compact { 260.0_f32 } else { 418.0_f32 };
    let lower_h = 250.0_f32;
    let two_cols = inner_w >= 780.0 && !compact;
    let lower_total = if compact {
        0.0
    } else if two_cols {
        lower_h
    } else {
        lower_h * 2.0 + 16.0
    };
    let total_h = graph_h + if compact { 16.0 } else { 16.0 + lower_total } + 16.0;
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
        let val_w = (tr_r.w - 20.0).max(24.0);
        let mut style = crate::painter::FontStyle::FluentSection;
        if ui.painter.measure_text_width(total_buf.as_str(), style) > val_w {
            style = NSM_SEMI;
        }
        if m == PerfMetric::Memory
            && ui.painter.measure_text_width(total_buf.as_str(), style) > val_w
        {
            if let Some((used, _)) = total_buf.as_str().split_once(" / ") {
                // Keep bytes in the compact tab; the chart caption carries bytes and percent.
                fmt_buf.clear();
                fmt_buf.push_str(used);
                total_buf.clear();
                let _ = write!(total_buf, "{fmt_buf}");
            }
        }
        kit::draw_ellipsis(
            ui,
            total_buf.as_str(),
            Rect::new(tr_r.x + 14.0, tr_r.y + 28.0, val_w, 26.0),
            style,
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
    let series = fl_perf::collect_series(state, active);
    let max_label_w = 120.0_f32;
    let device_name = state
        .latest
        .as_ref()
        .and_then(|s| fl_perf::device_name(state, &s.summary, active));
    let switch_l = tr("切换设备", "Switch device");
    let device_action = fl_perf::cycle_device_action(state, active);
    let switch_w = if device_action.is_some() {
        kit::button_width(ui, switch_l, None, false)
    } else {
        0.0
    };
    if let Some(device) = device_name {
        kit::draw_ellipsis(
            ui,
            device,
            Rect::new(body.x, body.y - 4.0, body.w - switch_w - 12.0, 26.0),
            kit::BASE_SEMI,
            TextAlign::Left,
            &t.text_1,
        );
    }
    if let Some(action) = device_action {
        let sr = Rect::new(body.x + body.w - switch_w, body.y - 4.0, switch_w, 26.0);
        kit::button(
            ui,
            sr,
            switch_l,
            None,
            kit::ButtonTone::Standard,
            false,
            true,
            action,
        );
    }
    let legend_y = body.y
        + if device_name.is_some() || switch_w > 0.0 {
            28.0
        } else {
            0.0
        };
    let caption = if active == PerfMetric::Memory {
        format_total(ui, state, active, &mut total_buf, &mut fmt_buf);
        sfmt.clear();
        let _ = write!(sfmt, "{} {}", tr("使用中", "In use"), total_buf.as_str());
        sfmt.as_str()
    } else {
        fl_perf::chart_caption(active, series.secondary().is_some())
    };
    kit::draw_ellipsis(
        ui,
        caption,
        Rect::new(
            body.x,
            legend_y,
            (body.w - max_label_w - 12.0).max(0.0),
            16.0,
        ),
        SMALL,
        TextAlign::Left,
        &t.text_2,
    );
    total_buf.clear();
    let ceiling = match active {
        PerfMetric::Network | PerfMetric::Disk => {
            fl_perf::format_chart_rate(&mut fmt_buf, series.max, ui.byte_unit)
        }
        PerfMetric::Memory => {
            if let Some(s) = state
                .latest
                .as_ref()
                .map(|s| &s.summary)
                .filter(|s| s.memory_total_bytes > 0)
            {
                let total = format_mem_unit_into(&mut fmt_buf, s.memory_total_bytes, ui.byte_unit);
                let _ = write!(total_buf, "{} {total}", tr("总计", "Total"));
            }
            total_buf.as_str()
        }
        _ => {
            let _ = write!(total_buf, "{:.0}%", series.max);
            total_buf.as_str()
        }
    };
    ui.painter.draw_text(
        ceiling,
        Rect::new(body.x + body.w - max_label_w, legend_y, max_label_w, 16.0),
        SMALL,
        TextAlign::Right,
        &t.text_3,
    );
    let graph_r = Rect::new(
        body.x,
        legend_y + 24.0,
        body.w,
        (body.h - (legend_y - body.y) - 44.0).max(80.0),
    );
    {
        let _gclip = ui.painter.push_clip(graph_r);
        graph::draw_graph(
            ui,
            graph_r,
            series.values(),
            series.max,
            false,
            31,
            fl_perf::series_revision(state, active),
            series.secondary(),
        );
    }
    fl_perf::draw_chart_hover(ui, viewport, graph_r, active, &series, &mut fmt_buf);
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
                fl_perf::top_processes_title(active),
                Rect::new(inner.x, inner.y, inner.w, 20.0),
                NSM_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            let top_r = Rect::new(inner.x, inner.y + 28.0, inner.w, (inner.h - 28.0).max(20.0));
            fl_perf::draw_top_processes(ui, state, active, top_r, &mut fmt_buf);
        }
    }

    drop(_clip);
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
    ui.fmt_buf = fmt_buf;
}
