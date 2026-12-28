//! Fluent "Performance" page (prototype `fluent/Performance.tsx` + `Graph.tsx`).

use std::fmt::Write as _;

use crate::painter::{Rect, TextAlign};
use crate::themes::shared::kit::{self, BASE, BASE_MED, SMALL, tr};
#[cfg(feature = "theme-fluent")]
use crate::themes::shared::kit::{BASE_SEMI, Icon, SECTION};
#[cfg(feature = "theme-fluent")]
use crate::themes::shared::tokens::RADIUS_XL;
use crate::{PerfMetric, UiAction, VeltUi, format_mem_unit_into, format_rate_unit_into};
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
fn metric_list(state: &AppState) -> ([PerfMetric; 7], usize) {
    let mut list = [PerfMetric::Cpu; 7];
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
    list[n] = PerfMetric::History;
    n += 1;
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

#[cfg(feature = "theme-fluent")]
struct Series {
    buf: [f32; 60],
    len: usize,
    max: f32,
    dashed: [f32; 60],
    dashed_on: bool,
}

#[cfg(feature = "theme-fluent")]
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
            let v = state.disk_active_history.copy_values(&mut out.buf);
            out.len = v.len();
            out.max = 100.0;
        }
        PerfMetric::Network => {
            if let Some(h) = state.active_net_history() {
                let v = h.rx.copy_values(&mut out.buf);
                out.len = v.len();
                let t = h.tx.copy_values(&mut out.dashed);
                let _ = t;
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

    // Header: title + History / Compact entries (no dead time-range stubs).
    #[allow(unused_mut)]
    let mut content_y = kit::page_header(ui, area, tr("性能", "Performance"), None, 32.0);
    let hist_l = tr("历史记录", "History");
    let comp_l = if ui.perf_compact {
        tr("标准视图", "Standard view")
    } else {
        tr("紧凑视图", "Compact view")
    };
    let hist_w = kit::button_width(ui, hist_l, None, false);
    let comp_w = kit::button_width(ui, comp_l, None, false);
    let right_edge = area.x + area.w - 24.0;
    let hist_r = Rect::new(right_edge - hist_w, area.y + 16.0, hist_w, 32.0);
    let comp_r = Rect::new(hist_r.x - 8.0 - comp_w, area.y + 16.0, comp_w, 32.0);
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
            Rect::new(comp_r.x - 8.0 - dns_w, area.y + 16.0, dns_w, 32.0),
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
                area.y + 16.0,
                (comp_r.x - area.x - 36.0).max(40.0),
                32.0,
            ),
            SMALL,
            TextAlign::Right,
            &t.text_2,
        );
    }

    let wide = area.w >= 860.0 && !ui.perf_compact;
    let left_w = 256.0_f32;
    let fmt_buf = std::mem::take(&mut ui.fmt_buf);
    let mut fmt_buf = fmt_buf;
    let fb = [0u8; 24];
    let content_h = area.h;

    if wide {
        // ── Left resource list ─────────────────────────────────────────────
        let list_x = area.x + 24.0;
        let mut ly = content_y + 4.0;
        let item_w = left_w;
        let item_h = if metric_count >= 7 { 58.0 } else { 68.0 };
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
            if m != PerfMetric::History {
                let s = collect_series(state, m);
                let _clip = ui.painter.push_clip(mini_r);
                crate::themes::shared::graph::draw_graph(
                    ui,
                    mini_r,
                    &s.buf[..s.len],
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
            if m != PerfMetric::History {
                draw_total(ui, state, m, Rect::new(tx, r.y + 38.0, tw, 16.0), 30.0);
            }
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
    let _ = content_h;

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
    if active == PerfMetric::History {
        ui.fmt_buf = fmt_buf;
        let px = right_x + 20.0;
        let pw = (right_w - 40.0).max(80.0);
        ui.draw_history_panel(viewport, px, pw, state);
        ui.clip_regions_since(hit_start, dbl_start, rclick_start, area);
        return;
    }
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
    let content_h = main_card_h
        + if compact {
            0.0
        } else {
            12.0 + detail_h.max(second_h)
        }
        + 16.0;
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
            20.0,
        );
        let model_owned: &str = if active == PerfMetric::Cpu {
            state
                .latest
                .as_ref()
                .map(|s| s.summary.cpu_name.as_str())
                .unwrap_or(tr("处理器", "Processor"))
        } else if active == PerfMetric::Network {
            state
                .latest
                .as_ref()
                .map(|s| s.summary.net_adapter_name.as_str())
                .unwrap_or(tr("网络适配器", "Network adapter"))
        } else if active == PerfMetric::Gpu {
            state
                .latest
                .as_ref()
                .map(|s| s.summary.gpu_name.as_str())
                .unwrap_or(tr("显卡", "Graphics card"))
        } else if active == PerfMetric::Npu {
            state
                .latest
                .as_ref()
                .and_then(|s| state.active_npu(&s.summary))
                .map(|n| n.name.as_str())
                .unwrap_or(tr("神经网络加速器", "Neural processor"))
        } else {
            metric_model(ui, state, active)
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
            tr("占用", "Usage"),
            Rect::new(graph_r.x, graph_r.y - 20.0, 160.0, 16.0),
            SMALL,
            TextAlign::Left,
            &t.text_2,
        );
        let mut mx_f = kit::StackFmt::<24>::new();
        if active == PerfMetric::Network {
            let _ = write!(mx_f, "{:.1} MB/s", s.max);
        } else {
            let _ = write!(mx_f, "{:.0}%", s.max);
        }
        ui.painter.draw_text(
            mx_f.as_str(),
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
                &s.buf[..s.len],
                s.max,
                false,
                20,
                state.view_rev,
                if s.dashed_on {
                    Some(&s.dashed[..s.len])
                } else {
                    None
                },
            );
            // Hover readout.
            if graph_r.contains(ui.hover_pos.0, ui.hover_pos.1) && s.len >= 2 {
                let u = ((ui.hover_pos.0 - graph_r.x) / graph_r.w).clamp(0.0, 1.0);
                let idx_f = u * (s.len - 1) as f32;
                let i0 = idx_f.floor() as usize;
                let i1 = (i0 + 1).min(s.len - 1);
                let v = s.buf[i0] + (s.buf[i1] - s.buf[i0]) * (idx_f - i0 as f32);
                let mut chip = kit::StackFmt::<40>::new();
                if active == PerfMetric::Network {
                    let _ = write!(chip, "{v:.1} MB/s");
                } else {
                    let _ = write!(chip, "{v:.0}%");
                }
                crate::themes::shared::graph::draw_hover(
                    ui,
                    graph_r,
                    &s.buf[..s.len],
                    s.max,
                    chip.as_str(),
                );
            }
        }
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
        let _ = fb;
    }
    y += main_card_h + 12.0;

    // Detail + top processes cards.
    if !compact && y + second_h > viewport.y - 2.0 && y < viewport.y + viewport.h + 2.0 {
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
                tr("占用最高的进程", "Top processes"),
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
            tr("占用最高的进程", "Top processes"),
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
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, area);
    ui.fmt_buf = fmt_buf;
    let _ = RADIUS_XL;
    let _ = Icon::Info;
}

#[cfg(feature = "theme-fluent")]
fn draw_total(ui: &VeltUi, state: &AppState, m: PerfMetric, r: Rect, _size: f32) {
    let t = ui.theme;
    let style = if r.h > 24.0 { SECTION } else { SMALL };
    let mut f = kit::StackFmt::<40>::new();
    let _ = write!(f, "{}", 0);
    let text: &str = match m {
        PerfMetric::Cpu => {
            f.clear();
            if let Some(s) = &state.latest {
                if let Some(c) = s.summary.cpu_rate() {
                    let _ = write!(f, "{c:.1}%");
                    f.as_str()
                } else {
                    "—"
                }
            } else {
                "—"
            }
        }
        PerfMetric::Memory => {
            let _ = write!(f, "{}", 0);
            ""
        }
        PerfMetric::Disk => {
            f.clear();
            if let Some(s) = &state.latest {
                if s.summary.disk_active_available {
                    let _ = write!(f, "{:.1}%", s.summary.disk_active_percent);
                    f.as_str()
                } else {
                    "—"
                }
            } else {
                "—"
            }
        }
        PerfMetric::Network => {
            f.clear();
            if let Some(s) = &state.latest {
                if let Some((rx, tx)) = s.summary.network_rates() {
                    let _ = write!(f, "{}", rx.saturating_add(tx) / 1024);
                    f.as_str()
                } else {
                    "—"
                }
            } else {
                "—"
            }
        }
        PerfMetric::Gpu => {
            f.clear();
            if let Some(s) = &state.latest {
                let _ = write!(f, "{:.1}%", s.summary.gpu_utilization_percent);
                f.as_str()
            } else {
                "—"
            }
        }
        PerfMetric::Npu => {
            f.clear();
            if let Some(s) = &state.latest {
                if let Some(n) = state.active_npu(&s.summary) {
                    let _ = write!(f, "{:.1}%", n.utilization_percent);
                    f.as_str()
                } else {
                    "—"
                }
            } else {
                "—"
            }
        }
        _ => "—",
    };
    if m == PerfMetric::Memory {
        // Memory totals need unit-aware formatting; caller rect is wide enough for a short pair.
        let mut b = kit::StackFmt::<24>::new();
        if let Some(s) = &state.latest {
            let used = s.summary.memory_used_bytes;
            let total = s.summary.memory_total_bytes.max(1);
            let pct = used as f32 / total as f32 * 100.0;
            let _ = write!(b, "{pct:.0}%");
        } else {
            let _ = write!(b, "—");
        }
        ui.painter
            .draw_text(b.as_str(), r, style, TextAlign::Left, &t.text_2);
        return;
    }
    if m == PerfMetric::Network {
        let mut b = kit::StackFmt::<24>::new();
        if let Some(s) = &state.latest {
            if let Some((rx, tx)) = s.summary.network_rates() {
                let total_bps = rx.saturating_add(tx);
                let mb = total_bps as f32 / (1024.0 * 1024.0);
                let _ = write!(b, "{mb:.1} MB/s");
            } else {
                let _ = write!(b, "—");
            }
        } else {
            let _ = write!(b, "—");
        }
        ui.painter
            .draw_text(b.as_str(), r, style, TextAlign::Left, &t.text_2);
        return;
    }
    ui.painter
        .draw_text(text, r, style, TextAlign::Left, &t.text_2);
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
            // Per-core utilization strip.
            if !s.per_core_cpu.is_empty() && y + 36.0 < r.y + r.h {
                let cores = s.per_core_cpu.len().min(32);
                let cw = ((r.w - (cores as f32 - 1.0) * 2.0) / cores as f32).max(4.0);
                for (i, &v) in s.per_core_cpu.iter().take(cores).enumerate() {
                    let bh = (r.h - (y - r.y) - 16.0).clamp(8.0, 36.0);
                    let br = Rect::new(r.x + i as f32 * (cw + 2.0), y, cw, bh);
                    ui.painter.fill_rounded_rect(br, 2.0, &t.track);
                    let filled = bh * (v / 100.0).clamp(0.0, 1.0);
                    if filled > 1.0 {
                        ui.painter.fill_rounded_rect(
                            Rect::new(br.x, br.y + bh - filled, cw, filled),
                            2.0,
                            &t.accent,
                        );
                    }
                }
            }
        }
        PerfMetric::Memory => {
            let mut b = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    b,
                    "{}",
                    format_mem_unit_into(fmt_buf, s.memory_used_bytes, ui.byte_unit)
                );
            }
            kv(ui, tr("使用中", "In use"), b.as_str(), fmt_buf);
            let total = s.memory_total_bytes.max(1);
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
                    format_mem_unit_into(fmt_buf, s.memory_commit_limit_bytes.max(1), ui.byte_unit)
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
            if s.disk_active_available {
                let _ = write!(b, "{:.1}%", s.disk_active_percent);
            } else {
                let _ = write!(b, "—");
            }
            kv(ui, tr("活动时间", "Active time"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    b,
                    "{}",
                    format_rate_unit_into(fmt_buf, s.disk_total_bytes_per_sec, ui.byte_unit)
                );
            }
            kv(ui, tr("吞吐量", "Throughput"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{}", s.disks.len());
            kv(ui, tr("物理磁盘", "Physical disks"), b.as_str(), fmt_buf);
            let smart_line = ui.disk_smart_health.first().map(|h| {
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
            if let Some((rx, tx)) = s.network_rates() {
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
            }
            let mut b = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    b,
                    "{}",
                    format_rate_unit_into(fmt_buf, s.net_link_speed_bps, ui.byte_unit)
                );
            }
            kv(ui, tr("链路速度", "Link speed"), b.as_str(), fmt_buf);
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{}", s.net_adapters.len());
            kv(ui, tr("适配器", "Adapters"), b.as_str(), fmt_buf);
        }
        PerfMetric::Gpu => {
            let mut b = kit::StackFmt::<32>::new();
            let _ = write!(b, "{:.1}%", s.gpu_utilization_percent);
            kv(ui, tr("利用率", "Utilization"), b.as_str(), fmt_buf);
            let mut used = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    used,
                    "{}",
                    format_mem_unit_into(fmt_buf, s.gpu_vram_used_bytes, ui.byte_unit)
                );
            }
            let mut total = kit::StackFmt::<32>::new();
            {
                let _ = write!(
                    total,
                    "{}",
                    format_mem_unit_into(fmt_buf, s.gpu_vram_total_bytes.max(1), ui.byte_unit)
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
                    format_mem_unit_into(fmt_buf, s.gpu_shared_vram_used_bytes, ui.byte_unit)
                );
            }
            kv(ui, tr("共享显存", "Shared VRAM"), b.as_str(), fmt_buf);
            #[cfg(feature = "plus")]
            {
                let gs = ui.plus.gpu_sensor;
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

pub(crate) fn draw_top_processes(
    ui: &mut VeltUi,
    state: &AppState,
    m: PerfMetric,
    r: Rect,
    fmt_buf: &mut String,
) {
    let t = ui.theme;
    let Some(snap) = &state.latest else {
        return;
    };
    // Pick up to 5 highest processes by the active metric (stack indices, no alloc).
    let mut top: [usize; 5] = [usize::MAX; 5];
    let val = |p: &velt_core::ProcessSample| -> f32 {
        match m {
            PerfMetric::Cpu => p.cpu_percent,
            PerfMetric::Memory => p.private_working_set as f32,
            PerfMetric::Disk => p.disk_bytes_per_sec as f32,
            PerfMetric::Network => p.net_bps as f32,
            PerfMetric::Gpu => p.gpu_percent,
            _ => 0.0,
        }
    };
    for (i, p) in snap.processes.iter().enumerate() {
        let v = val(p);
        for slot in 0..5 {
            if top[slot] == usize::MAX || v > val(&snap.processes[top[slot]]) {
                for k in (slot + 1..5).rev() {
                    top[k] = top[k - 1];
                }
                top[slot] = i;
                break;
            }
        }
    }
    let row_h = 36.0;
    for (slot, &idx) in top.iter().enumerate() {
        if idx == usize::MAX {
            break;
        }
        let y = r.y + slot as f32 * row_h;
        if y + row_h > r.y + r.h + 2.0 {
            break;
        }
        let p = &snap.processes[idx];
        ui.draw_process_icon(&p.exe_path, Rect::new(r.x, y + 9.0, 18.0, 18.0));
        kit::draw_ellipsis(
            ui,
            &p.name,
            Rect::new(r.x + 28.0, y, (r.w - 110.0).max(60.0), row_h),
            BASE,
            TextAlign::Left,
            &t.text_1,
        );
        let mut b = kit::StackFmt::<32>::new();
        let s: &str = match m {
            PerfMetric::Memory => {
                format_mem_unit_into(fmt_buf, p.private_working_set, ui.byte_unit)
            }
            PerfMetric::Disk | PerfMetric::Network => {
                format_rate_unit_into(fmt_buf, p.disk_bytes_per_sec.max(p.net_bps), ui.byte_unit)
            }
            PerfMetric::Gpu => {
                let _ = write!(b, "{:.1}%", p.gpu_percent);
                b.as_str()
            }
            _ => {
                let _ = write!(b, "{:.1}%", p.cpu_percent);
                b.as_str()
            }
        };
        ui.painter.draw_text(
            s,
            Rect::new(r.x + r.w - 96.0, y, 96.0, row_h),
            BASE,
            TextAlign::Right,
            &t.text_1,
        );
        ui.push_hit(
            Rect::new(r.x, y, r.w, row_h),
            UiAction::OpenProInspectorPid(p.pid),
        );
    }
}
