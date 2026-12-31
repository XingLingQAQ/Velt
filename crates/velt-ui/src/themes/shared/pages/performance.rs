//! Fluent "Performance" page (prototype `fluent/Performance.tsx` + `Graph.tsx`).

use std::fmt::Write as _;

use crate::painter::{Rect, TextAlign};
use crate::themes::shared::kit::{self, BASE, BASE_MED, SMALL, tr};
#[cfg(feature = "theme-fluent")]
use crate::themes::shared::kit::{BASE_SEMI, Icon, SECTION};
#[cfg(feature = "theme-fluent")]
use crate::themes::shared::tokens::RADIUS_XL;
use crate::{
    PerfMetric, UiAction, VeltUi, format_link_speed_into, format_mem_unit_into,
    format_rate_unit_into,
};
use velt_core::{NetworkAvailability, SystemSummary};
use velt_state::AppState;

#[cfg(feature = "theme-fluent")]
const BASE_METRICS: [PerfMetric; 5] = [
    PerfMetric::Cpu,
    PerfMetric::Memory,
    PerfMetric::Disk,
    PerfMetric::Network,
    PerfMetric::Gpu,
];

#[cfg(feature = "theme-fluent")]
fn metric_list(state: &AppState) -> ([PerfMetric; 6], usize) {
    let mut list = [PerfMetric::Cpu; 6];
    let mut n = 0usize;
    for m in BASE_METRICS {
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

#[cfg(feature = "theme-fluent")]
fn metric_name(m: PerfMetric) -> &'static str {
    match m {
        PerfMetric::Cpu => "CPU",
        PerfMetric::Memory => tr("内存", "Memory"),
        PerfMetric::Disk => tr("磁盘", "Disk"),
        PerfMetric::Network => tr("网络", "Network"),
        PerfMetric::Gpu => "GPU",
        PerfMetric::Npu => "NPU",
        PerfMetric::History => tr("历史记录", "History"),
    }
}

#[cfg(feature = "theme-fluent")]
fn metric_model(ui: &VeltUi, state: &AppState, m: PerfMetric) -> &'static str {
    let _ = ui;
    match m {
        PerfMetric::Cpu => {
            if state
                .latest
                .as_ref()
                .is_some_and(|s| !s.summary.cpu_name.is_empty())
            {
                ""
            } else {
                tr("处理器", "Processor")
            }
        }
        PerfMetric::Memory => tr("物理内存", "Physical memory"),
        PerfMetric::Disk => tr("磁盘性能", "Disk"),
        PerfMetric::Network => tr("网络适配器", "Network adapter"),
        PerfMetric::Gpu => tr("显卡", "Graphics card"),
        PerfMetric::Npu => tr("神经网络加速器", "Neural processor"),
        _ => "",
    }
}

pub(crate) struct Series {
    buf: [f32; 60],
    len: usize,
    pub(crate) max: f32,
    dashed: [f32; 60],
    dashed_len: usize,
}

fn rate_ceiling(series: &Series) -> f32 {
    let peak = series
        .values()
        .iter()
        .chain(series.secondary().into_iter().flatten())
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0_f32, f32::max);
    (peak * 1.1).max(0.01)
}

pub(crate) fn disk_rate(state: &AppState, summary: &SystemSummary) -> Option<u64> {
    if summary.telemetry_pending {
        return None;
    }
    if state.selected_disk_instance.is_some() {
        let d = state
            .active_disk(summary)
            .filter(|d| d.throughput_available)?;
        Some(d.read_bytes_per_sec.saturating_add(d.write_bytes_per_sec))
    } else {
        summary
            .disk_throughput_available
            .then_some(summary.disk_total_bytes_per_sec)
    }
}

pub(crate) fn network_rates(state: &AppState, summary: &SystemSummary) -> Option<(u64, u64, u64)> {
    let selection = state.selected_net_adapter;
    if summary.network_availability_for(selection) != NetworkAvailability::Ready {
        return None;
    }
    if let Some(luid) = selection {
        let adapter = summary.net_adapters.iter().find(|a| a.luid == luid)?;
        return Some((
            adapter.rx_bytes_per_sec,
            adapter.tx_bytes_per_sec,
            adapter.link_speed_bps,
        ));
    }
    let has_hardware = summary.net_adapters.iter().any(|a| a.is_hardware);
    Some(
        summary
            .net_adapters
            .iter()
            .filter(|a| a.is_hardware || !has_hardware)
            .fold((0_u64, 0_u64, 0_u64), |(rx, tx, link), a| {
                (
                    rx.saturating_add(a.rx_bytes_per_sec),
                    tx.saturating_add(a.tx_bytes_per_sec),
                    link.saturating_add(a.link_speed_bps),
                )
            }),
    )
}

pub(crate) fn device_name<'a>(
    state: &AppState,
    summary: &'a SystemSummary,
    metric: PerfMetric,
) -> Option<&'a str> {
    match metric {
        PerfMetric::Disk => Some(
            state
                .active_disk(summary)
                .map_or(tr("所有磁盘", "All disks"), |d| d.instance.as_str()),
        ),
        PerfMetric::Network => Some(match state.selected_net_adapter {
            Some(id) => summary
                .net_adapters
                .iter()
                .find(|a| a.luid == id)
                .map_or(tr("适配器已断开", "Adapter disconnected"), |a| {
                    a.name.as_str()
                }),
            None => velt_core::i18n::strings().ui_performance.net_all_active,
        }),
        PerfMetric::Gpu => state.active_gpu(summary).map(|g| g.name.as_str()),
        PerfMetric::Npu => state.active_npu(summary).map(|n| n.name.as_str()),
        _ => None,
    }
    .filter(|name| !name.is_empty())
}

pub(crate) fn is_rate_chart(metric: PerfMetric) -> bool {
    matches!(metric, PerfMetric::Disk | PerfMetric::Network)
}

pub(crate) fn top_processes_title(state: &AppState, metric: PerfMetric) -> &'static str {
    if metric == PerfMetric::Network
        && state
            .latest
            .as_ref()
            .is_some_and(|s| s.summary.process_net_source == velt_core::ProcessNetSource::TcpOnly)
    {
        tr("全机进程 · 仅可测 TCP", "System-wide · measured TCP only")
    } else if matches!(
        metric,
        PerfMetric::Disk | PerfMetric::Network | PerfMetric::Gpu
    ) {
        tr("全系统进程排行", "Top processes · system-wide")
    } else {
        tr("占用最高的进程", "Top processes")
    }
}

pub(crate) fn format_chart_rate(
    buf: &mut String,
    mib_per_second: f32,
    unit: velt_core::ByteUnit,
) -> &str {
    format_rate_unit_into(
        buf,
        (mib_per_second as f64 * 1_048_576.0).round() as u64,
        unit,
    )
}

impl Series {
    pub(crate) fn values(&self) -> &[f32] {
        &self.buf[..self.len]
    }

    pub(crate) fn secondary(&self) -> Option<&[f32]> {
        (self.dashed_len != 0).then_some(&self.dashed[..self.dashed_len])
    }
}

pub(crate) fn collect_series(state: &AppState, m: PerfMetric) -> Series {
    let mut out = Series {
        buf: [0.0; 60],
        len: 0,
        max: 100.0,
        dashed: [0.0; 60],
        dashed_len: 0,
    };
    match m {
        PerfMetric::Cpu => {
            let v = state.cpu_history.copy_values(&mut out.buf);
            out.len = v.len();
            out.max = 100.0;
        }
        PerfMetric::Memory => {
            let v = state.mem_history.copy_values(&mut out.buf);
            out.len = v.len();
            out.max = 100.0;
        }
        PerfMetric::Disk => {
            let history = match &state.selected_disk_instance {
                Some(instance) => state.disk_histories.get(instance),
                None => Some(&state.disk_history),
            };
            if let Some(history) = history {
                out.len = history.copy_values(&mut out.buf).len();
            }
            out.max = rate_ceiling(&out);
        }
        PerfMetric::Network => {
            if let Some(h) = state.active_net_history() {
                let v = h.copy_total(&mut out.buf);
                out.len = v.len();
                out.dashed_len = h.tx.copy_values(&mut out.dashed).len();
            }
            out.max = rate_ceiling(&out);
        }
        PerfMetric::Gpu => {
            let v = state.active_gpu_history().copy_values(&mut out.buf);
            out.len = v.len();
            out.max = 100.0;
        }
        PerfMetric::Npu => {
            let v = state.active_npu_history().copy_values(&mut out.buf);
            out.len = v.len();
            out.max = 100.0;
        }
        _ => {}
    }
    out
}

pub(crate) fn series_revision(state: &AppState, metric: PerfMetric) -> u64 {
    // Changing metrics does not change the snapshot revision. A chart slot is reused.
    state.view_rev.wrapping_mul(8).wrapping_add(metric as u64)
}

pub(crate) fn chart_caption(metric: PerfMetric, has_secondary: bool) -> &'static str {
    match metric {
        PerfMetric::Network if has_secondary => {
            tr("收发合计 / 发送（虚线）", "Total / send (dashed)")
        }
        PerfMetric::Network => tr("网络速率", "Throughput"),
        PerfMetric::Disk => tr("吞吐量", "Throughput"),
        _ => tr("占用", "Usage"),
    }
}

pub(crate) fn draw_chart_hover(
    ui: &mut VeltUi,
    viewport: Rect,
    graph: Rect,
    metric: PerfMetric,
    series: &Series,
    fmt_buf: &mut String,
) {
    use crate::themes::shared::graph::{draw_hover, sample_at};
    if let Some(rect) = graph.intersect(viewport) {
        ui.perf_chart_rect = rect;
        ui.dbl_regions.push(crate::DoubleClickRegion {
            rect,
            action: crate::DoubleClickAction::TogglePerfCompact,
        });
    }
    let cursor = ui.hover_pos;
    if !viewport.contains(cursor.0, cursor.1) || ui.any_overlay_open() {
        return;
    }
    if let Some(sample) = sample_at(graph, cursor, series.values()) {
        let mut label = kit::StackFmt::<96>::new();
        let text = if is_rate_chart(metric) {
            let value = format_chart_rate(fmt_buf, sample.1, ui.byte_unit);
            if metric == PerfMetric::Network {
                let _ = write!(label, "{} ", tr("合计", "Total"));
            }
            let _ = write!(label, "{value}");
            if let Some((_, tx)) = series
                .secondary()
                .and_then(|values| sample_at(graph, cursor, values))
            {
                let tx = format_chart_rate(fmt_buf, tx, ui.byte_unit);
                let _ = write!(label, " / {} {tx}", tr("发送", "Send"));
            }
            label.as_str()
        } else {
            let _ = write!(label, "{:.1}%", sample.1);
            label.as_str()
        };
        draw_hover(ui, graph, sample, series.max, text);
    }
}

pub(crate) fn draw_header(ui: &mut VeltUi, area: Rect, active: PerfMetric) -> f32 {
    let title = tr("性能", "Performance");
    let mut y = kit::page_header(ui, area, title, None, 32.0);
    let history = active == PerfMetric::History;
    let history_l = if history {
        tr("返回实时", "Back to live")
    } else {
        tr("历史记录", "History")
    };
    let compact_l = if ui.perf_compact {
        tr("标准视图", "Standard view")
    } else {
        tr("紧凑视图", "Compact view")
    };
    let dns_l = velt_core::i18n::strings().ui_hunter.btn_flush_dns;
    let actions = [
        Some((
            history_l,
            UiAction::SelectMetric(if history {
                PerfMetric::Cpu
            } else {
                PerfMetric::History
            }),
        )),
        (!history).then_some((compact_l, UiAction::TogglePerfCompact)),
        (active == PerfMetric::Network).then_some((dns_l, UiAction::FlushDnsCache)),
    ];
    let buttons = actions.into_iter().flatten();
    let width: f32 = buttons
        .clone()
        .map(|(label, _)| kit::button_width(ui, label, None, false) + 8.0)
        .sum();
    let title_style = if kit::is_neutral(ui) {
        kit::NTITLE
    } else {
        kit::TITLE
    };
    let title_w = ui.painter.measure_text_width(title, title_style);
    let mut by = area.y + 16.0;
    if title_w + width + 60.0 > area.w {
        by = y;
        y += 42.0;
    }
    let mut right = area.x + area.w - 24.0;
    for (label, action) in buttons {
        let w = kit::button_width(ui, label, None, false);
        right -= w;
        kit::button(
            ui,
            Rect::new(right, by, w, 32.0),
            label,
            None,
            kit::ButtonTone::Standard,
            false,
            true,
            action,
        );
        right -= 8.0;
    }
    y
}

pub(crate) fn cycle_device_action(state: &AppState, m: PerfMetric) -> Option<UiAction> {
    let snap = state.latest.as_ref()?;
    let s = &snap.summary;
    match m {
        PerfMetric::Disk => {
            if s.disks.is_empty() {
                return None;
            }
            let cur = state
                .selected_disk_instance
                .as_deref()
                .and_then(|sel| s.disks.iter().position(|d| d.instance == sel));
            let next = match cur {
                None => Some(0),
                Some(i) if i + 1 < s.disks.len() => Some(i + 1),
                _ => None,
            };
            Some(UiAction::SelectDisk(next))
        }
        PerfMetric::Network => {
            if s.net_adapters.is_empty() {
                return None;
            }
            let cur = state
                .selected_net_adapter
                .and_then(|sel| s.net_adapters.iter().position(|a| a.luid == sel));
            let next = match cur {
                None => Some(s.net_adapters[0].luid),
                Some(i) if i + 1 < s.net_adapters.len() => Some(s.net_adapters[i + 1].luid),
                _ => None,
            };
            Some(UiAction::SelectNetAdapter(next))
        }
        PerfMetric::Gpu => {
            if s.gpus.len() < 2 {
                return None;
            }
            let cur = state
                .selected_gpu_luid
                .or_else(|| s.gpus.first().map(|g| g.luid))
                .and_then(|luid| s.gpus.iter().position(|g| g.luid == luid))
                .unwrap_or(0);
            let next = s.gpus[(cur + 1) % s.gpus.len()].luid;
            Some(UiAction::SelectGpu(Some(next)))
        }
        PerfMetric::Npu => {
            if s.npus.len() < 2 {
                return None;
            }
            let cur = state
                .selected_npu_luid
                .or_else(|| s.npus.first().map(|n| n.luid))
                .and_then(|luid| s.npus.iter().position(|n| n.luid == luid))
                .unwrap_or(0);
            let next = s.npus[(cur + 1) % s.npus.len()].luid;
            Some(UiAction::SelectNpu(Some(next)))
        }
        _ => None,
    }
}

#[cfg(feature = "theme-fluent")]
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

    let content_y = draw_header(ui, area, active);
    if active == PerfMetric::History {
        let viewport = Rect::new(
            area.x + 24.0,
            content_y,
            area.w - 48.0,
            (area.y + area.h - content_y - 8.0).max(60.0),
        );
        let hit_start = ui.hit_regions.len();
        ui.draw_history_panel(
            viewport,
            viewport.x + 20.0,
            (viewport.w - 40.0).max(80.0),
            state,
        );
        ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
        return;
    }

    let wide = area.w >= 860.0 && !ui.perf_compact;
    let left_w = 256.0_f32;
    let fmt_buf = std::mem::take(&mut ui.fmt_buf);
    let mut fmt_buf = fmt_buf;

    if wide {
        // ── Left resource list ─────────────────────────────────────────────
        let list_x = area.x + 24.0;
        let mut ly = content_y + 4.0;
        let item_w = left_w;
        let item_h = if metric_count >= 6 { 58.0 } else { 68.0 };
        for (idx, m) in metrics[..metric_count].iter().copied().enumerate() {
            let r = Rect::new(list_x, ly, item_w, item_h);
            let on = m == active;
            let hov = kit::hovered(ui, r);
            if on {
                ui.painter.fill_rounded_rect(r, 4.0, &t.nav_active);
                ui.painter.fill_rounded_rect(
                    Rect::new(r.x, r.y + item_h * 0.5 - 8.0, 3.0, 16.0),
                    1.5,
                    &t.accent,
                );
            } else if hov {
                ui.painter.fill_rounded_rect(r, 4.0, &t.hover);
            }
            let mini_h = (item_h - 20.0).max(28.0);
            let mini_r = Rect::new(
                r.x + 12.0,
                r.y + ((item_h - mini_h) * 0.5).round(),
                64.0,
                mini_h,
            );
            ui.painter.fill_rounded_rect(mini_r, 4.0, &t.card);
            ui.painter.stroke_rounded_rect(mini_r, 4.0, 1.0, &t.border);
            {
                let s = collect_series(state, m);
                let _clip = ui.painter.push_clip(mini_r);
                crate::themes::shared::graph::draw_graph(
                    ui,
                    mini_r,
                    s.values(),
                    s.max,
                    true,
                    10 + idx * 2,
                    state.view_rev,
                    None,
                );
            }
            let tx = r.x + 88.0;
            let tw = (r.w - 96.0).max(60.0);
            ui.painter.draw_text(
                metric_name(m),
                Rect::new(tx, r.y + 4.0, tw, 20.0),
                BASE_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            let model = metric_model(ui, state, m);
            ui.painter.draw_text(
                model,
                Rect::new(tx, r.y + 22.0, tw, 16.0),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
            draw_total(
                ui,
                state,
                m,
                Rect::new(tx, r.y + 38.0, tw, 16.0),
                &mut fmt_buf,
            );
            ui.push_hit(r, UiAction::SelectMetric(m));
            ly += item_h + 4.0;
        }
    } else {
        // Compact horizontal resource buttons.
        let mut bx = area.x + 24.0;
        let total_w = (area.w - 48.0).max(80.0);
        let bw = ((total_w - (metric_count.saturating_sub(1)) as f32 * 4.0)
            / metric_count.max(1) as f32)
            .floor()
            .clamp(40.0, 112.0);
        for m in metrics[..metric_count].iter().copied() {
            let r = Rect::new(bx, content_y, bw, 36.0);
            let on = m == active;
            ui.painter
                .fill_rounded_rect(r, 4.0, &if on { t.nav_active } else { t.subtle });
            if on {
                ui.painter
                    .fill_rounded_rect(Rect::new(r.x, r.y + 10.0, 3.0, 16.0), 1.5, &t.accent);
            }
            kit::draw_ellipsis(
                ui,
                metric_name(m),
                r,
                BASE,
                TextAlign::Center,
                &if on { t.text_1 } else { t.text_2 },
            );
            ui.push_hit(r, UiAction::SelectMetric(m));
            bx += bw + 4.0;
        }
    }

    // ── Right content ──────────────────────────────────────────────────────
    let right_x = if wide {
        area.x + 24.0 + left_w + 20.0
    } else {
        area.x + 24.0
    };
    let right_y = if wide {
        content_y + 4.0
    } else {
        content_y + 48.0
    };
    let right_w = if wide {
        (area.x + area.w - 24.0 - right_x).max(160.0)
    } else {
        (area.w - 48.0).max(80.0)
    };
    let viewport = Rect::new(
        right_x,
        right_y,
        right_w,
        (area.y + area.h - 8.0 - right_y).max(60.0),
    );
    let content_hit_start = ui.hit_regions.len();
    let compact = ui.perf_compact;
    let graph_h = if compact { 150.0_f32 } else { 256.0_f32 };
    let main_card_h = 24.0 + 30.0 + 16.0 + 20.0 + graph_h + 18.0 + 24.0;
    let grid_two = right_w >= 700.0 && !compact;
    let detail_two = if grid_two {
        ((right_w - 12.0) * 0.5).floor()
    } else {
        right_w
    };
    let detail_h = if compact { 0.0_f32 } else { 260.0_f32 };
    let second_h = if grid_two { detail_h } else { 232.0_f32 };
    let lower_h = if compact {
        0.0
    } else if grid_two {
        12.0 + detail_h
    } else {
        24.0 + detail_h + second_h
    };
    let content_h = main_card_h + lower_h + 16.0;
    let scroll = kit::begin_scroll(ui, viewport, content_h);
    let _clip = ui.painter.push_clip(viewport);
    let mut y = viewport.y - scroll;

    let main_r = Rect::new(right_x, y.round(), right_w, main_card_h);
    if main_r.y + main_r.h > viewport.y - 2.0 && main_r.y < viewport.y + viewport.h + 2.0 {
        kit::card(ui, main_r);
        let px = main_r.x + 20.0;
        let title_w = main_r.w - 40.0;
        // Heading: metric name + total.
        ui.painter.draw_text(
            metric_name(active),
            Rect::new(px, main_r.y + 18.0, 120.0, 28.0),
            SECTION,
            TextAlign::Left,
            &t.text_1,
        );
        let name_w = ui.painter.measure_text_width(metric_name(active), SECTION);
        draw_total(
            ui,
            state,
            active,
            Rect::new(
                px + name_w + 8.0,
                main_r.y + 18.0,
                title_w - name_w - 8.0,
                28.0,
            ),
            &mut fmt_buf,
        );
        let model_owned: &str = if active == PerfMetric::Cpu {
            state
                .latest
                .as_ref()
                .map(|s| s.summary.cpu_name.as_str())
                .unwrap_or(tr("处理器", "Processor"))
        } else {
            state
                .latest
                .as_ref()
                .and_then(|s| device_name(state, &s.summary, active))
                .unwrap_or_else(|| metric_model(ui, state, active))
        };
        let device_action = cycle_device_action(state, active);
        let switch_l = tr("切换设备", "Switch device");
        let switch_w = if device_action.is_some() {
            kit::button_width(ui, switch_l, None, false)
        } else {
            0.0
        };
        if switch_w > 0.0 {
            let switch_r = Rect::new(px + title_w - switch_w, main_r.y + 44.0, switch_w, 28.0);
            kit::button(
                ui,
                switch_r,
                switch_l,
                None,
                kit::ButtonTone::Subtle,
                false,
                true,
                device_action.unwrap_or(UiAction::None),
            );
        }
        let model_w = (title_w - if switch_w > 0.0 { switch_w + 8.0 } else { 0.0 }).max(80.0);
        if !model_owned.is_empty() {
            kit::draw_ellipsis(
                ui,
                model_owned,
                Rect::new(px, main_r.y + 48.0, model_w, 20.0),
                BASE,
                TextAlign::Right,
                &t.text_2,
            );
        }
        let s = collect_series(state, active);
        let graph_r = Rect::new(px, main_r.y + 84.0, title_w, graph_h);
        // Chart caption row.
        ui.painter.draw_text(
            chart_caption(active, s.secondary().is_some()),
            Rect::new(
                graph_r.x,
                graph_r.y - 20.0,
                (graph_r.w - 104.0).max(0.0),
                16.0,
            ),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        let mut mx_f = kit::StackFmt::<24>::new();
        let ceiling = if is_rate_chart(active) {
            format_chart_rate(&mut fmt_buf, s.max, ui.byte_unit)
        } else {
            let _ = write!(mx_f, "{:.0}%", s.max);
            mx_f.as_str()
        };
        ui.painter.draw_text(
            ceiling,
            Rect::new(graph_r.x + graph_r.w - 100.0, graph_r.y - 20.0, 100.0, 16.0),
            SMALL,
            TextAlign::Right,
            &t.text_2,
        );
        ui.painter.fill_rounded_rect(graph_r, 4.0, &t.card);
        ui.painter.stroke_rounded_rect(graph_r, 4.0, 1.0, &t.border);
        {
            let _gclip = ui.painter.push_clip(graph_r);
            crate::themes::shared::graph::draw_graph(
                ui,
                graph_r,
                s.values(),
                s.max,
                false,
                24,
                series_revision(state, active),
                s.secondary(),
            );
        }
        draw_chart_hover(ui, viewport, graph_r, active, &s, &mut fmt_buf);
        ui.painter.draw_text(
            tr("60 秒前", "60 s ago"),
            Rect::new(graph_r.x, graph_r.y + graph_r.h + 6.0, 100.0, 16.0),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        ui.painter.draw_text(
            tr("现在", "Now"),
            Rect::new(
                graph_r.x + graph_r.w - 60.0,
                graph_r.y + graph_r.h + 6.0,
                60.0,
                16.0,
            ),
            SMALL,
            TextAlign::Right,
            &t.text_2,
        );
    }
    y += main_card_h + 12.0;

    // Detail + top processes cards.
    if !compact && y + detail_h > viewport.y - 2.0 && y < viewport.y + viewport.h + 2.0 {
        let d1 = Rect::new(right_x, y.round(), detail_two, detail_h);
        kit::card(ui, d1);
        ui.painter.draw_text(
            tr("详细信息", "Details"),
            Rect::new(d1.x + 20.0, d1.y + 16.0, d1.w - 40.0, 24.0),
            BASE_SEMI,
            TextAlign::Left,
            &t.text_1,
        );
        draw_details(
            ui,
            state,
            active,
            Rect::new(d1.x + 20.0, d1.y + 50.0, d1.w - 40.0, d1.h - 64.0),
            &mut fmt_buf,
        );

        if grid_two {
            let d2 = Rect::new(right_x + detail_two + 12.0, y.round(), detail_two, second_h);
            kit::card(ui, d2);
            ui.painter.draw_text(
                top_processes_title(state, active),
                Rect::new(d2.x + 20.0, d2.y + 16.0, d2.w - 40.0, 24.0),
                BASE_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            draw_top_processes(
                ui,
                state,
                active,
                Rect::new(d2.x + 20.0, d2.y + 50.0, d2.w - 40.0, d2.h - 64.0),
                &mut fmt_buf,
            );
        }
    }
    if !compact
        && !grid_two
        && y + detail_h + 12.0 + second_h > viewport.y - 2.0
        && y + detail_h + 12.0 < viewport.y + viewport.h + 2.0
    {
        let d2 = Rect::new(right_x, (y + detail_h + 12.0).round(), detail_two, second_h);
        kit::card(ui, d2);
        ui.painter.draw_text(
            top_processes_title(state, active),
            Rect::new(d2.x + 20.0, d2.y + 16.0, d2.w - 40.0, 24.0),
            BASE_SEMI,
            TextAlign::Left,
            &t.text_1,
        );
        draw_top_processes(
            ui,
            state,
            active,
            Rect::new(d2.x + 20.0, d2.y + 50.0, d2.w - 40.0, d2.h - 64.0),
            &mut fmt_buf,
        );
    }
    ui.clip_regions_since(content_hit_start, dbl_start, rclick_start, viewport);
    ui.fmt_buf = fmt_buf;
    let _ = RADIUS_XL;
    let _ = Icon::Info;
}

#[cfg(feature = "theme-fluent")]
fn draw_total(ui: &VeltUi, state: &AppState, m: PerfMetric, r: Rect, fmt_buf: &mut String) {
    let style = if r.h > 24.0 { SECTION } else { SMALL };
    let mut f = kit::StackFmt::<40>::new();
    let text = if let Some(s) = state.latest.as_ref().map(|s| &s.summary) {
        if is_rate_chart(m) {
            let rate = match m {
                PerfMetric::Disk => disk_rate(state, s),
                PerfMetric::Network => {
                    network_rates(state, s).map(|(rx, tx, _)| rx.saturating_add(tx))
                }
                _ => None,
            };
            rate.map_or("—", |v| format_rate_unit_into(fmt_buf, v, ui.byte_unit))
        } else {
            if let Some(pct) = match m {
                PerfMetric::Cpu => s.cpu_rate(),
                PerfMetric::Memory => (s.memory_total_bytes > 0)
                    .then(|| 100.0 * s.memory_used_bytes as f32 / s.memory_total_bytes as f32),
                PerfMetric::Gpu if !s.gpu_pending => {
                    state.active_gpu(s).map(|g| g.utilization_percent)
                }
                PerfMetric::Npu if !s.gpu_pending => {
                    state.active_npu(s).map(|n| n.utilization_percent)
                }
                _ => None,
            } {
                let _ = write!(f, "{pct:.1}%");
                f.as_str()
            } else {
                "—"
            }
        }
    } else {
        "—"
    };
    ui.painter
        .draw_text(text, r, style, TextAlign::Left, &ui.theme.text_2);
}

pub(crate) fn draw_details(
    ui: &mut VeltUi,
    state: &AppState,
    m: PerfMetric,
    r: Rect,
    fmt_buf: &mut String,
) {
    let t = ui.theme;
    let mut y = r.y;
    let row_h = 30.0;
    let mut f = kit::StackFmt::<64>::new();
    let _ = write!(f, "{}", 0);
    let mut kv = |ui: &mut VeltUi, label: &str, value: &str, fmt_buf: &mut String| {
        if y + row_h > r.y + r.h + 4.0 {
            return;
        }
        ui.painter.draw_text(
            label,
            Rect::new(r.x, y, (r.w * 0.5).max(80.0), row_h),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        kit::draw_ellipsis(
            ui,
            value,
            Rect::new(r.x + r.w * 0.45, y, r.w * 0.55, row_h),
            BASE,
            TextAlign::Right,
            &t.text_1,
        );
        y += row_h;
        let _ = fmt_buf;
    };
    let Some(snap) = &state.latest else {
        kv(
            ui,
            tr("状态", "Status"),
            tr("等待采样…", "Waiting for a sample…"),
            fmt_buf,
        );
        return;
    };
    let s = &snap.summary;
    match m {
        PerfMetric::Cpu => {
            let mut b = kit::StackFmt::<32>::new();
            if let Some(c) = s.cpu_rate() {
                let _ = write!(b, "{c:.1}%");
            } else {
                let _ = write!(b, "—");
            }
            kv(ui, tr("利用率", "Utilization"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{}", s.logical_cpus);
            kv(
                ui,
                tr("逻辑处理器", "Logical processors"),
                b.as_str(),
                fmt_buf,
            );
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{}", s.process_count);
            kv(ui, tr("进程", "Processes"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{}", s.thread_count);
            kv(ui, tr("线程", "Threads"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{:.2} GHz", s.cpu_mhz as f32 / 1000.0);
            kv(ui, tr("速度", "Speed"), b.as_str(), fmt_buf);
        }
        PerfMetric::Memory => {
            if s.memory_total_bytes == 0 {
                kv(ui, tr("使用中", "In use"), "—", fmt_buf);
                return;
            }
            let mut b = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    b,
                    "{}",
                    format_mem_unit_into(fmt_buf, s.memory_used_bytes, ui.byte_unit)
                );
            }
            kv(ui, tr("使用中", "In use"), b.as_str(), fmt_buf);
            let total = s.memory_total_bytes;
            let mut b = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    b,
                    "{}",
                    format_mem_unit_into(
                        fmt_buf,
                        total.saturating_sub(s.memory_used_bytes),
                        ui.byte_unit
                    )
                );
            }
            kv(ui, tr("可用", "Available"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            {
                let _ = write!(b, "{}", format_mem_unit_into(fmt_buf, total, ui.byte_unit));
            }
            kv(ui, tr("总计", "Total"), b.as_str(), fmt_buf);
            let mut com = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    com,
                    "{}",
                    format_mem_unit_into(fmt_buf, s.memory_committed_bytes, ui.byte_unit)
                );
            }
            let mut lim = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    lim,
                    "{}",
                    if s.memory_commit_limit_bytes > 0 {
                        format_mem_unit_into(fmt_buf, s.memory_commit_limit_bytes, ui.byte_unit)
                    } else {
                        "—"
                    }
                );
            }
            let mut b = kit::StackFmt::<80>::new();
            let _ = write!(b, "{} / {}", com.as_str(), lim.as_str());
            kv(ui, tr("已提交", "Committed"), b.as_str(), fmt_buf);
            if let Some(c) = s.memory_compressed_bytes {
                let mut b = kit::StackFmt::<32>::new();
                {
                    let _ = write!(b, "{}", format_mem_unit_into(fmt_buf, c, ui.byte_unit));
                }
                kv(ui, tr("压缩内存", "Compressed"), b.as_str(), fmt_buf);
            }
        }
        PerfMetric::Disk => {
            let mut b = kit::StackFmt::<32>::new();
            let disk = state.active_disk(s);
            let active = if s.telemetry_pending {
                None
            } else if state.selected_disk_instance.is_some() {
                disk.filter(|d| d.active_available)
                    .map(|d| d.active_percent)
            } else {
                s.disk_active_available.then_some(s.disk_active_percent)
            };
            if let Some(active) = active {
                let _ = write!(b, "{active:.1}%");
            } else {
                let _ = write!(b, "—");
            }
            kv(ui, tr("活动时间", "Active time"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(
                b,
                "{}",
                disk_rate(state, s).map_or("—", |v| format_rate_unit_into(
                    fmt_buf,
                    v,
                    ui.byte_unit
                ))
            );
            kv(ui, tr("吞吐量", "Throughput"), b.as_str(), fmt_buf);
            if disk.is_none() {
                let mut b = kit::StackFmt::<32>::new();
                let _ = write!(b, "{}", s.disks.len());
                kv(ui, tr("物理磁盘", "Physical disks"), b.as_str(), fmt_buf);
            }
            let smart_line = disk
                .and_then(|d| d.device_number)
                .and_then(|id| ui.disk_smart_health.iter().find(|h| h.drive_index == id))
                .map(|h| {
                    (
                        h.status.label(),
                        h.remaining_life_percent,
                        h.temperature_celsius,
                    )
                });
            if let Some((status, life, temp)) = smart_line {
                let mut sb = kit::StackFmt::<96>::new();
                let _ = write!(sb, "{status}");
                if let Some(life) = life {
                    let _ = write!(sb, " · {life}%");
                }
                if let Some(temp) = temp {
                    let _ = write!(sb, " · {temp}°C");
                }
                kv(ui, "S.M.A.R.T.", sb.as_str(), fmt_buf);
            }
        }
        PerfMetric::Network => {
            let rates = network_rates(state, s);
            if let Some((rx, tx, _)) = rates {
                let mut b = kit::StackFmt::<32>::new();
                {
                    let _ = write!(b, "{}", format_rate_unit_into(fmt_buf, rx, ui.byte_unit));
                }
                kv(ui, tr("接收", "Receive"), b.as_str(), fmt_buf);
                let mut b = kit::StackFmt::<32>::new();
                {
                    let _ = write!(b, "{}", format_rate_unit_into(fmt_buf, tx, ui.byte_unit));
                }
                kv(ui, tr("发送", "Send"), b.as_str(), fmt_buf);
            } else {
                kv(ui, tr("接收", "Receive"), "—", fmt_buf);
                kv(ui, tr("发送", "Send"), "—", fmt_buf);
            }
            let mut b = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    b,
                    "{}",
                    format_link_speed_into(fmt_buf, rates.map_or(0, |(_, _, link)| link))
                );
            }
            kv(ui, tr("链路速度", "Link speed"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{}", s.net_adapters.len());
            kv(ui, tr("适配器", "Adapters"), b.as_str(), fmt_buf);
        }
        PerfMetric::Gpu => {
            let Some(gpu) = state.active_gpu(s).filter(|_| !s.gpu_pending) else {
                kv(ui, tr("利用率", "Utilization"), "—", fmt_buf);
                return;
            };
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{:.1}%", gpu.utilization_percent);
            kv(ui, tr("利用率", "Utilization"), b.as_str(), fmt_buf);
            let mut used = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    used,
                    "{}",
                    format_mem_unit_into(fmt_buf, gpu.vram_used_bytes, ui.byte_unit)
                );
            }
            let mut total = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    total,
                    "{}",
                    format_mem_unit_into(fmt_buf, gpu.vram_total_bytes, ui.byte_unit)
                );
            }
            let mut b = kit::StackFmt::<80>::new();
            let _ = write!(b, "{} / {}", used.as_str(), total.as_str());
            kv(ui, tr("专用显存", "Dedicated VRAM"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    b,
                    "{}",
                    format_mem_unit_into(fmt_buf, gpu.shared_vram_used_bytes, ui.byte_unit)
                );
            }
            kv(ui, tr("共享显存", "Shared VRAM"), b.as_str(), fmt_buf);
            #[cfg(feature = "plus")]
            {
                let vendor_gpus = ui
                    .plus
                    .hardware_sensors
                    .as_ref()
                    .map_or(&[][..], |hw| hw.vendor_gpus.as_slice());
                let same_vendor_count = s
                    .gpus
                    .iter()
                    .filter(|g| g.vendor_id == gpu.vendor_id)
                    .count();
                // The resolver can fall back to the first sensor of a vendor. Do
                // that only if the selection and sensor are both unambiguous.
                let matched = vendor_gpus.iter().find(|reading| {
                    gpu.pci_bus
                        .zip(gpu.pci_device)
                        .zip(gpu.pci_function)
                        .is_some()
                        && reading.pci_bus == gpu.pci_bus
                        && reading.pci_device == gpu.pci_device
                        && reading.pci_function == gpu.pci_function
                });
                let readings = if let Some(reading) = matched {
                    std::slice::from_ref(reading)
                } else if same_vendor_count == 1 && vendor_gpus.len() == 1 {
                    vendor_gpus
                } else {
                    &[]
                };
                let gs = velt_core::plus::GpuSensorSummary::resolve(Some(gpu), readings);
                if let Some(temp) = gs.temperature_celsius {
                    let mut b = kit::StackFmt::<24>::new();
                    let _ = write!(b, "{temp} °C");
                    kv(ui, tr("显卡温度", "GPU temp"), b.as_str(), fmt_buf);
                }
                if let Some(w) = gs.power_watts {
                    let mut b = kit::StackFmt::<24>::new();
                    let _ = write!(b, "{w:.1} W");
                    kv(ui, tr("显卡功耗", "GPU power"), b.as_str(), fmt_buf);
                }
                if let Some(mhz) = gs.gfx_clock_mhz {
                    let mut b = kit::StackFmt::<24>::new();
                    let _ = write!(b, "{mhz} MHz");
                    kv(ui, tr("显卡频率", "GPU clock"), b.as_str(), fmt_buf);
                }
                if gs.fan_rpm.is_some() || gs.fan_percent.is_some() {
                    let mut b = kit::StackFmt::<32>::new();
                    match (gs.fan_rpm, gs.fan_percent) {
                        (Some(rpm), Some(pct)) => {
                            let _ = write!(b, "{rpm} RPM · {pct}%");
                        }
                        (Some(rpm), None) => {
                            let _ = write!(b, "{rpm} RPM");
                        }
                        (None, Some(pct)) => {
                            let _ = write!(b, "{pct}%");
                        }
                        (None, None) => {}
                    }
                    kv(ui, tr("显卡风扇", "GPU fan"), b.as_str(), fmt_buf);
                }
            }
        }
        PerfMetric::Npu => {
            if let Some(n) = state.active_npu(s) {
                let mut b = kit::StackFmt::<32>::new();
                let _ = write!(b, "{:.1}%", n.utilization_percent);
                kv(ui, tr("利用率", "Utilization"), b.as_str(), fmt_buf);
                kv(ui, tr("适配器", "Adapter"), n.name.as_str(), fmt_buf);
            }
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{}", s.npus.len());
            kv(ui, tr("加速器数量", "NPUs"), b.as_str(), fmt_buf);
        }
        _ => {}
    }
    let _ = BASE_MED;
}

fn process_usage(p: &velt_core::ProcessSample, metric: PerfMetric) -> f64 {
    match metric {
        PerfMetric::Cpu => f64::from(p.cpu_percent),
        PerfMetric::Memory => p.private_working_set as f64,
        PerfMetric::Disk => p.disk_bytes_per_sec as f64,
        PerfMetric::Network => p.net_bps as f64,
        PerfMetric::Gpu => f64::from(p.gpu_percent),
        _ => 0.0,
    }
}

fn top_processes(
    processes: &[velt_core::ProcessSample],
    metric: PerfMetric,
    summary: Option<&SystemSummary>,
) -> [usize; 5] {
    let mut top = [usize::MAX; 5];
    let mut scores = [0.0; 5];
    for (i, p) in processes.iter().enumerate() {
        if metric == PerfMetric::Network
            && summary.is_some_and(|s| s.net_status_for(p.into()) != velt_core::RateStatus::Ready)
        {
            continue;
        }
        if metric == PerfMetric::Gpu && summary.is_some_and(|s| !s.gpu_status_for(p).measured()) {
            continue;
        }
        let v = process_usage(p, metric);
        if p.pid == 0 || !v.is_finite() || v <= 0.0 {
            continue;
        }
        if let Some(slot) = scores.iter().position(|&score| v > score) {
            top.copy_within(slot..4, slot + 1);
            scores.copy_within(slot..4, slot + 1);
            top[slot] = i;
            scores[slot] = v;
        }
    }
    top
}

pub(crate) fn draw_top_processes(
    ui: &mut VeltUi,
    state: &AppState,
    m: PerfMetric,
    r: Rect,
    fmt_buf: &mut String,
) {
    let t = ui.theme;
    let processes = state
        .latest
        .as_ref()
        .map_or(&[][..], |s| s.processes.as_slice());
    let no_physical_attribution = m == PerfMetric::Disk
        && state.latest.as_ref().is_some_and(|s| {
            s.summary.process_io_source != velt_core::ProcessIoSource::PhysicalDisk
        });
    let top = if no_physical_attribution {
        [usize::MAX; 5]
    } else {
        top_processes(processes, m, state.latest.as_ref().map(|s| &s.summary))
    };
    if top[0] == usize::MAX {
        ui.painter.draw_text(
            if m == PerfMetric::Npu {
                tr(
                    "暂无按进程统计的 NPU 数据",
                    "NPU usage isn’t available by process",
                )
            } else if no_physical_attribution {
                tr(
                    "当前无法按进程归因磁盘读写",
                    "Per-process disk activity unavailable",
                )
            } else if state.latest.is_none() {
                tr("等待采样…", "Waiting for a sample…")
            } else {
                tr("当前没有明显占用", "No active usage to show")
            },
            Rect::new(r.x, r.y, r.w, 48.0),
            BASE,
            TextAlign::Left,
            &t.text_2,
        );
        return;
    }
    let row_h = (r.h / 5.0).floor().clamp(28.0, 36.0);
    for (slot, &idx) in top.iter().enumerate() {
        if idx == usize::MAX {
            break;
        }
        let y = r.y + slot as f32 * row_h;
        if y + row_h > r.y + r.h + 2.0 {
            break;
        }
        let p = &processes[idx];
        let row = Rect::new(r.x, y, r.w, row_h);
        if kit::hovered(ui, row) {
            ui.painter.fill_rounded_rect(row, 5.0, &t.hover);
        }
        ui.draw_process_icon(
            &p.exe_path,
            Rect::new(r.x + 4.0, y + (row_h - 18.0) * 0.5, 18.0, 18.0),
        );
        let mut b = kit::StackFmt::<32>::new();
        let s: &str = match m {
            PerfMetric::Memory => {
                format_mem_unit_into(fmt_buf, p.private_working_set, ui.byte_unit)
            }
            PerfMetric::Disk => format_rate_unit_into(fmt_buf, p.disk_bytes_per_sec, ui.byte_unit),
            PerfMetric::Network => format_rate_unit_into(fmt_buf, p.net_bps, ui.byte_unit),
            PerfMetric::Gpu => {
                let _ = write!(b, "{:.1}%", p.gpu_percent);
                b.as_str()
            }
            _ => {
                let _ = write!(b, "{:.1}%", p.cpu_percent);
                b.as_str()
            }
        };
        let value_w = ui.painter.measure_text_width(s, BASE).ceil() + 3.0;
        kit::draw_ellipsis(
            ui,
            &p.name,
            Rect::new(r.x + 30.0, y, (r.w - value_w - 44.0).max(0.0), row_h),
            BASE,
            TextAlign::Left,
            &t.text_1,
        );
        ui.painter.draw_text(
            s,
            Rect::new(r.x + r.w - value_w - 4.0, y, value_w, row_h),
            BASE,
            TextAlign::Right,
            &t.text_1,
        );
        ui.push_hit(row, UiAction::InspectInstance(p.pid, p.create_time));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_switch_uses_the_selected_adapter_before_the_next_snapshot() {
        let mut state = AppState::default();
        let adapter = |luid, rx, hardware| velt_core::NetworkAdapterSample {
            luid,
            name: format!("NIC {luid}"),
            description: String::new(),
            is_hardware: hardware,
            is_default_egress: false,
            rx_bytes_per_sec: rx,
            tx_bytes_per_sec: 10,
            link_speed_bps: 1_000_000_000,
        };
        let mut summary = SystemSummary {
            telemetry_pending: false,
            network_status: velt_core::SampleStatus::Ready,
            net_adapters: vec![
                adapter(1, 100, true),
                adapter(2, 200, true),
                adapter(3, 900, false),
            ],
            active_net_adapter_luid: None,
            ..Default::default()
        };
        assert_eq!(
            network_rates(&state, &summary),
            Some((300, 20, 2_000_000_000))
        );
        state.select_net_adapter(Some(3));
        assert_eq!(
            network_rates(&state, &summary),
            Some((900, 10, 1_000_000_000))
        );
        assert_eq!(
            device_name(&state, &summary, PerfMetric::Network),
            Some("NIC 3")
        );
        summary.net_pending_luids.push(3);
        assert_eq!(network_rates(&state, &summary), None);
        state.select_net_adapter(Some(4));
        assert_eq!(network_rates(&state, &summary), None);
    }

    #[test]
    fn network_chart_includes_upload_and_keeps_the_selected_scope_and_gaps() {
        let mut state = AppState::default();
        let mut nic = velt_state::NetworkHistory::default();
        for (rx, tx) in [(0.0, 3.0), (f32::NAN, f32::NAN), (2.0, 4.0)] {
            nic.rx.push(rx);
            nic.tx.push(tx);
        }
        state.net_histories.insert(8, nic);
        state.net_all_history.rx.push(1.0);
        state.net_all_history.tx.push(2.0);
        assert_eq!(collect_series(&state, PerfMetric::Network).values(), &[3.0]);
        state.select_net_adapter(Some(8));
        let series = collect_series(&state, PerfMetric::Network);
        assert_eq!(series.values()[0], 3.0);
        assert!(series.values()[1].is_nan());
        assert_eq!(series.values()[2], 6.0);
        assert_eq!(series.secondary().unwrap()[2], 4.0);
        assert!(series.max >= 6.0);
        state.select_net_adapter(Some(9));
        assert!(
            collect_series(&state, PerfMetric::Network)
                .values()
                .is_empty()
        );
    }

    #[test]
    fn disk_selection_does_not_fall_back_to_the_aggregate_series() {
        let mut state = AppState::default();
        state.disk_history.push(40.0);
        let mut disk = velt_state::RingBuffer::new();
        disk.push(7.0);
        state.disk_histories.insert("Disk 1".into(), disk);
        assert_eq!(collect_series(&state, PerfMetric::Disk).values(), &[40.0]);
        state.select_disk(Some("Disk 1".into()));
        assert_eq!(collect_series(&state, PerfMetric::Disk).values(), &[7.0]);
        state.select_disk(Some("Disk 2".into()));
        assert!(collect_series(&state, PerfMetric::Disk).values().is_empty());
    }
}
