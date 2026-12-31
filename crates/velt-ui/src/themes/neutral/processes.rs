//! Neutral "Processes" page (prototype `src/neutral/Processes.tsx`).

use std::fmt::Write as _;

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::painter::{Rect, TextAlign, UiGlyph};
use crate::themes::neutral::tokens::RADIUS_CARD;
use crate::themes::shared::kit::{
    self, Icon, NSM, NSM_MED, NTITLE, SMALL, SMALL_MED, alpha, mix, tr,
};
use crate::{
    ContextMenuItem, ContextMenuState, ContextTarget, DoubleClickAction, DoubleClickRegion,
    RClickRegion, UiAction, VeltUi, format_mem_unit_into, format_rate_unit_into,
};
use velt_state::{AppState, ProcessFilter, ProcessListItem, ProcessRow, SortColumn};

const CHECK_COL: f32 = 32.0;

const COLS: [SortColumn; 6] = [
    SortColumn::Cpu,
    SortColumn::Memory,
    SortColumn::Disk,
    SortColumn::Net,
    SortColumn::Gpu,
    SortColumn::Threads,
];
const CARDS: [SortColumn; 4] = [
    SortColumn::Cpu,
    SortColumn::Memory,
    SortColumn::Gpu,
    SortColumn::Net,
];

fn metric_col(state: &AppState) -> SortColumn {
    match state.sort {
        SortColumn::Cpu
        | SortColumn::Memory
        | SortColumn::Disk
        | SortColumn::Net
        | SortColumn::Gpu
        | SortColumn::Threads => state.sort,
        _ => SortColumn::Memory,
    }
}

fn metric_label(col: SortColumn) -> &'static str {
    match col {
        SortColumn::Cpu => "CPU",
        SortColumn::Gpu => "GPU",
        SortColumn::Memory => tr("内存", "Memory"),
        SortColumn::Disk => tr("磁盘", "Disk"),
        SortColumn::Net => tr("网络", "Network"),
        SortColumn::Threads => velt_core::i18n::strings().ui_processes.col_threads,
        _ => "",
    }
}

fn column_enabled(ui: &VeltUi, col: SortColumn) -> bool {
    match col {
        SortColumn::Cpu => ui.neutral.cols_off & 1 == 0,
        SortColumn::Memory => ui.neutral.cols_off & 2 == 0,
        SortColumn::Disk => ui.show_col_disk,
        SortColumn::Net => ui.show_col_net,
        SortColumn::Gpu => ui.show_col_gpu,
        SortColumn::Threads => ui.show_col_threads,
        _ => false,
    }
}

fn load_unit(col: SortColumn, v: f32) -> f32 {
    // Prototype `load()`: full scales are {cpu:12, gpu:9, mem:1500MB, disk:18MB/s, net:6MB/s}.
    let full = match col {
        SortColumn::Cpu => 12.0,
        SortColumn::Gpu => 9.0,
        SortColumn::Memory => 1500.0,
        SortColumn::Disk => 18.0,
        SortColumn::Net => 6.0,
        _ => 1.0,
    };
    let x = (v / full).clamp(0.0, 1.0).powf(0.6);
    (x * 12.0).round() / 12.0
}

fn row_load(col: SortColumn, row: &ProcessRow) -> f32 {
    match col {
        SortColumn::Cpu => load_unit(col, row.cpu_percent),
        SortColumn::Gpu => load_unit(col, row.gpu_percent),
        SortColumn::Memory => load_unit(col, row.memory_bytes as f32 / 1_048_576.0),
        SortColumn::Disk => load_unit(col, row.disk_bytes_per_sec as f32 / 1_048_576.0),
        SortColumn::Net => load_unit(col, row.net_bps as f32 / 1_048_576.0),
        _ => 0.0,
    }
}

fn format_cell<'a>(ui: &VeltUi, row: &ProcessRow, col: SortColumn, buf: &'a mut String) -> &'a str {
    buf.clear();
    match col {
        SortColumn::Cpu => {
            let _ = write!(buf, "{:.1}%", row.cpu_percent);
            buf.as_str()
        }
        SortColumn::Gpu => row.gpu_status.format_percent(buf, row.gpu_percent),
        SortColumn::Memory => format_mem_unit_into(buf, row.memory_bytes, ui.byte_unit),
        SortColumn::Disk if row.io_pending => {
            velt_core::i18n::strings().ui_performance.pending_sample
        }
        SortColumn::Disk => format_rate_unit_into(buf, row.disk_bytes_per_sec, ui.byte_unit),
        SortColumn::Net => row.net_status.format_rate(buf, row.net_bps, ui.byte_unit),
        SortColumn::Threads => {
            let _ = write!(buf, "{} / {}", row.threads, row.handles);
            buf.as_str()
        }
        _ => "—",
    }
}

fn kind_label(row: &ProcessRow) -> &'static str {
    match row.category {
        velt_core::ProcessCategory::App => tr("应用", "App"),
        velt_core::ProcessCategory::Background => tr("后台", "Background"),
        velt_core::ProcessCategory::Windows => tr("系统", "System"),
    }
}

fn draw_panel_right(ui: &VeltUi, r: Rect, color: &D2D1_COLOR_F) {
    ui.painter.stroke_rounded_rect(r, 2.0, 1.5, color);
    let x = (r.x + r.w - r.w * 6.0 / 18.0).round() - 0.5;
    ui.painter
        .draw_line(x, r.y + 1.0, x, r.y + r.h - 1.0, 1.5, color);
}

fn draw_columns3(ui: &VeltUi, r: Rect, color: &D2D1_COLOR_F) {
    ui.painter.stroke_rounded_rect(r, 2.0, 1.4, color);
    let x1 = r.x + r.w * 0.36;
    let x2 = r.x + r.w * 0.66;
    ui.painter
        .draw_line(x1, r.y + 1.0, x1, r.y + r.h - 1.0, 1.2, color);
    ui.painter
        .draw_line(x2, r.y + 1.0, x2, r.y + r.h - 1.0, 1.2, color);
}

/// Draws a MiniWave (line + ground fill) from a fixed-capacity sample buffer.
pub(crate) fn draw_mini_wave(
    ui: &VeltUi,
    r: Rect,
    values: &[f32],
    max: f32,
    line_w: f32,
    ground: f32,
    color: D2D1_COLOR_F,
) {
    if r.w <= 2.0 || r.h <= 2.0 {
        return;
    }
    let pad = line_w.max(1.0);
    let max = max.max(0.001);
    let draw_n = values.len().min(60);
    let stroke = alpha(color, 1.0);
    let fill = alpha(color, ground);
    let mut prev: Option<(f32, f32)> = None;
    // Build the ground fill as vertical strips beneath the polyline.
    if draw_n >= 2 {
        for (i, &value) in values.iter().take(draw_n).enumerate() {
            if !value.is_finite() {
                prev = None;
                continue;
            }
            let t = i as f32 / (draw_n - 1) as f32;
            let v = (value / max).clamp(0.0, 1.0);
            let x = r.x + t * r.w;
            let y = r.y + r.h - pad - v * (r.h - pad * 2.0);
            if let Some((px, py)) = prev {
                ui.painter.fill_rect(
                    Rect::new(
                        px,
                        py.min(y).min(r.y + r.h - 1.0),
                        (x - px).max(0.6),
                        (r.y + r.h - py.min(y)).max(0.0),
                    ),
                    &fill,
                );
                ui.painter.draw_line(px, py, x, y, line_w, &stroke);
            }
            prev = Some((x, y));
        }
    } else if let [value] = values
        && value.is_finite()
    {
        let y = r.y + r.h - pad - (value / max).clamp(0.0, 1.0) * (r.h - pad * 2.0);
        ui.painter.fill_circle(r.x + r.w - pad, y, pad, &stroke);
    }
}

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect, items: &[ProcessListItem]) {
    let area = if state.leak_filter_only {
        let r = Rect::new(area.x + 24.0, area.y + 3.0, area.w - 48.0, 28.0);
        kit::button(
            ui,
            r,
            tr("仅看异常 · 清除筛选", "Anomalies only · Clear filter"),
            None,
            kit::ButtonTone::Standard,
            true,
            true,
            UiAction::ToggleLeakFilter,
        );
        Rect::new(area.x, area.y + 34.0, area.w, (area.h - 34.0).max(1.0))
    } else {
        area
    };
    let t = ui.theme;
    let en = kit::is_en();
    let h = ui.height;
    let active = metric_col(state);
    ui.neutral.cols_sort = active;
    let can_inspect = state.selected_process.is_some();
    let show_drawer = ui.drawer_open && can_inspect;

    // ── Page header: title + process command buttons ────────────────────
    let content_y = kit::page_header(ui, area, tr("进程", "Processes"), None, 34.0);
    let selected = state.selected_process.and_then(|key| {
        items
            .iter()
            .find(|i| i.focus_key(state.mode) == Some(key))
            .map(|i| (key.0, key.1, i.row.is_efficiency_mode))
    });
    let det_label = tr("详细信息", "Details");
    let run_label = tr("运行新任务", "Run new task");
    let end_label = tr("结束任务", "End task");
    let eco_label = tr("效率模式", "Efficiency mode");
    let det_tw = ui.painter.measure_text_width(det_label, NSM_MED);
    let run_tw = ui.painter.measure_text_width(run_label, NSM_MED);
    let det_w = (det_tw + 16.0 + 8.0 + 24.0).ceil();
    let run_w = (run_tw + 16.0 + 8.0 + 24.0).ceil();
    let end_w = kit::button_width(ui, end_label, Some(Icon::Glyph(UiGlyph::Stop)), false);
    let eco_w = kit::button_width(ui, eco_label, Some(Icon::Glyph(UiGlyph::Leaf)), false);
    let wide_tools = area.w >= 860.0;
    let run_r = Rect::new(area.x + area.w - 24.0 - run_w, area.y + 15.0, run_w, 34.0);
    let pause_r = Rect::new(run_r.x - 6.0 - 34.0, area.y + 15.0, 34.0, 34.0);
    let det_r = Rect::new(pause_r.x - 6.0 - det_w, area.y + 15.0, det_w, 34.0);
    let eco_r = Rect::new(det_r.x - 6.0 - eco_w, area.y + 15.0, eco_w, 34.0);
    let end_r = Rect::new(eco_r.x - 4.0 - end_w, area.y + 15.0, end_w, 34.0);
    {
        let hov = can_inspect && kit::hovered(ui, det_r);
        let radius = crate::themes::neutral::tokens::RADIUS_CONTROL;
        let bg = if show_drawer {
            t.track
        } else if hov {
            t.control_hover
        } else {
            t.control
        };
        if can_inspect && !t.high_contrast {
            ui.painter.draw_shadow_rounded_rect(det_r, radius, 0.16);
        }
        ui.painter.fill_rounded_rect(det_r, radius, &bg);
        ui.painter
            .stroke_rounded_rect(det_r, radius, 1.0, &t.control_line);
        let fg = if can_inspect { t.text_1 } else { t.text_3 };
        draw_panel_right(
            ui,
            Rect::new(det_r.x + 12.0, det_r.y + 9.0, 16.0, 16.0),
            &fg,
        );
        ui.painter.draw_text(
            det_label,
            Rect::new(det_r.x + 36.0, det_r.y, det_tw + 4.0, det_r.h),
            NSM_MED,
            TextAlign::Left,
            &fg,
        );
        if can_inspect {
            ui.push_hit(det_r, UiAction::ToggleDrawer);
        }
    }
    // Pause / resume live list updates.
    {
        let hov = kit::hovered(ui, pause_r);
        let radius = crate::themes::neutral::tokens::RADIUS_CONTROL;
        if state.paused || hov {
            ui.painter.fill_rounded_rect(
                pause_r,
                radius,
                &if state.paused {
                    t.track
                } else {
                    t.control_hover
                },
            );
        }
        ui.painter
            .stroke_rounded_rect(pause_r, radius, 1.0, &t.control_line);
        kit::draw_icon(
            ui,
            Icon::Glyph(if state.paused {
                UiGlyph::Play
            } else {
                UiGlyph::Pause
            }),
            Rect::new(pause_r.x + 9.0, pause_r.y + 9.0, 16.0, 16.0),
            if state.paused { t.text_1 } else { t.text_2 },
        );
        ui.push_hit(pause_r, UiAction::TogglePause);
    }
    if wide_tools {
        let eco_action = selected.map_or(UiAction::None, |(pid, ct, on)| {
            UiAction::SetEfficiencyModePid(pid, ct, !on)
        });
        let eco_on = selected.is_some_and(|(_, _, on)| on);
        if eco_on {
            ui.painter.fill_rounded_rect(eco_r, 6.0, &t.track);
        }
        kit::button(
            ui,
            eco_r,
            eco_label,
            Some(Icon::Glyph(UiGlyph::Leaf)),
            kit::ButtonTone::Standard,
            false,
            selected.is_some(),
            eco_action,
        );
        kit::button(
            ui,
            end_r,
            end_label,
            Some(Icon::Glyph(UiGlyph::Stop)),
            kit::ButtonTone::Standard,
            false,
            selected.is_some(),
            UiAction::EndSelected,
        );
    }
    kit::button(
        ui,
        run_r,
        run_label,
        Some(Icon::Plus),
        kit::ButtonTone::Accent,
        false,
        true,
        UiAction::OpenRunModal,
    );

    // ── Layout metrics (based on actual content width, not outer window) ─
    let inner_x = area.x + 24.0;
    let inner_w = (area.w - 48.0).max(80.0);
    let inner_y = content_y;
    let inner_bottom = area.y + area.h - 16.0;
    let side = inner_w >= 840.0 && inner_bottom - inner_y >= 440.0;
    // Only reserve the side inspector column while the details inspector is
    // actually open and the content area is wide enough for a clean split.
    let aside_w = if side && show_drawer {
        (inner_w * 0.42).clamp(320.0, 376.0)
    } else {
        0.0
    };
    let aside_gap = if side && show_drawer { 12.0 } else { 0.0 };
    let main_w = (inner_w - aside_w - aside_gap).max(240.0);
    let tight = main_w < 820.0;
    let mut y = inner_y;

    // Anomaly banner (same actions as Paper / Fluent).
    {
        let alerts = state.leak_alerts();
        let alert_count = alerts.len();
        if let Some((primary_key, primary_kind)) = alerts
            .iter()
            .max_by_key(|a| a.kind.severity())
            .map(|a| (a.key, a.kind))
        {
            let sp = &velt_core::i18n::strings().ui_processes;
            let br = Rect::new(inner_x, y, inner_w, 32.0);
            ui.painter
                .fill_rounded_rect(br, 6.0, &alpha(t.text_1, 0.05));
            ui.painter
                .stroke_rounded_rect(br, 6.0, 1.0, &alpha(t.text_1, 0.16));
            kit::draw_icon(
                ui,
                Icon::Glyph(UiGlyph::Warning),
                Rect::new(br.x + 10.0, br.y + 9.0, 14.0, 14.0),
                t.text_1,
            );
            let proc_name = state
                .latest
                .as_ref()
                .and_then(|s| {
                    s.processes
                        .iter()
                        .find(|p| velt_core::ProcessKey::from(*p) == primary_key)
                })
                .map_or(sp.fallback_proc_name, |p| p.name.as_str());
            let mut msg = kit::StackFmt::<160>::new();
            let _ = write!(
                msg,
                "{}{}{}{} {}",
                sp.anomaly_banner_prefix,
                alert_count,
                sp.anomaly_banner_mid,
                proc_name,
                primary_kind.label()
            );
            kit::draw_ellipsis(
                ui,
                msg.as_str(),
                Rect::new(br.x + 30.0, br.y, (br.w - 190.0).max(80.0), br.h),
                SMALL,
                TextAlign::Left,
                &t.text_1,
            );
            let close_r = Rect::new(br.x + br.w - 28.0, br.y + 4.0, 24.0, 24.0);
            let reveal_l = sp.btn_locate_proc;
            let rw = kit::button_width(ui, reveal_l, None, true);
            let reveal_r = Rect::new(close_r.x - 4.0 - rw, br.y + 4.0, rw, 24.0);
            kit::button(
                ui,
                reveal_r,
                reveal_l,
                None,
                kit::ButtonTone::Subtle,
                true,
                true,
                UiAction::RevealAnomaly(primary_key),
            );
            let xr = Rect::new(close_r.x, close_r.y, 24.0, 24.0);
            kit::draw_icon(
                ui,
                Icon::Close,
                Rect::new(xr.x + 5.0, xr.y + 5.0, 14.0, 14.0),
                t.text_2,
            );
            ui.push_hit(xr, UiAction::DismissAnomalyBanner);
            y += 40.0;
        }
    }

    let kind_col = !tight;
    let kind_w = if kind_col { 84.0 } else { 0.0 };
    let col_w = 96.0_f32;
    let mut cols = [SortColumn::Cpu; COLS.len()];
    let mut n_cols = 0;
    for m in COLS {
        if m == active || column_enabled(ui, m) {
            cols[n_cols] = m;
            n_cols += 1;
        }
    }
    let threads_w = (ui
        .painter
        .measure_text_width(metric_label(SortColumn::Threads), SMALL_MED)
        + 40.0)
        .ceil()
        .max(130.0);
    let width_of = |col| {
        if col == SortColumn::Threads {
            threads_w
        } else {
            col_w
        }
    };
    let fixed = 2.0 + CHECK_COL + 12.0 + 44.0 + kind_w;
    let name_budget = if side && show_drawer { 300.0 } else { 154.0 };
    let metrics_w = kit::fit_process_columns(
        &mut cols,
        &mut n_cols,
        active,
        main_w - fixed - name_budget,
        col_w,
        threads_w,
    );

    let mut fmt_buf = std::mem::take(&mut ui.fmt_buf);
    let mut sfmt = kit::StackFmt::<160>::new();

    // ── Metric cards ────────────────────────────────────────────────────
    let show_cards = h >= 620.0 && (inner_w >= 680.0 || h >= 706.0);
    if show_cards {
        let four = inner_w >= 680.0;
        let grid_cols = if four { 4 } else { 2 };
        let gap = 12.0_f32;
        let card_w = ((inner_w - gap * (grid_cols - 1) as f32) / grid_cols as f32).max(80.0);
        let card_h = 92.0_f32;
        let rows = if four { 1 } else { 2 };
        let snap = state.latest.as_ref().map(|s| &s.summary);
        let total_gb = snap
            .map(|s| s.memory_total_bytes as f64 / 1_073_741_824.0)
            .unwrap_or(0.0);
        let used_gb = snap
            .map(|s| s.memory_used_bytes as f64 / 1_073_741_824.0)
            .unwrap_or(0.0);
        let net_rates = snap.and_then(|s| s.network_rates());
        let proc_count = state
            .latest
            .as_ref()
            .map(|s| s.processes.len())
            .unwrap_or(0);
        for (i, &m) in CARDS.iter().enumerate() {
            let gx = i % grid_cols;
            let gy = i / grid_cols;
            let cr = Rect::new(
                inner_x + gx as f32 * (card_w + gap),
                y + gy as f32 * (card_h + gap),
                card_w,
                card_h,
            );
            let on = m == active;
            let hov = kit::hovered(ui, cr);
            let radius = RADIUS_CARD;
            ui.painter.fill_rounded_rect(cr, radius, &t.card);
            if hov && !on {
                ui.painter.fill_rounded_rect(cr, radius, &t.subtle);
            }
            let border = if on { alpha(t.ink, 0.35) } else { t.card_line };
            ui.painter.stroke_rounded_rect(cr, radius, 1.0, &border);

            ui.painter.draw_text(
                metric_label(m),
                Rect::new(cr.x + 16.0, cr.y + 10.0, cr.w - 100.0, 16.0),
                SMALL,
                TextAlign::Left,
                &t.text_3,
            );
            sfmt.clear();
            match m {
                SortColumn::Memory if total_gb > 0.0 => {
                    let _ = write!(sfmt, "{:.0}%", (used_gb / total_gb) * 100.0);
                }
                SortColumn::Cpu | SortColumn::Gpu => {
                    if let Some(rate) = snap.and_then(|s| {
                        if m == SortColumn::Cpu {
                            s.cpu_rate()
                        } else {
                            s.widget_gpu_rate()
                        }
                    }) {
                        let _ = write!(sfmt, "{rate:.1}%");
                    }
                }
                SortColumn::Net => {
                    if let Some((rx, tx)) = net_rates {
                        let _ = write!(
                            sfmt,
                            "{}",
                            format_rate_unit_into(
                                &mut fmt_buf,
                                rx.saturating_add(tx),
                                ui.byte_unit
                            )
                        );
                    }
                }
                _ => {}
            }
            if sfmt.as_str().is_empty() {
                let _ = write!(sfmt, "—");
            }
            ui.painter.draw_text(
                sfmt.as_str(),
                Rect::new(cr.x + 16.0, cr.y + 27.0, cr.w - 28.0, 32.0),
                NTITLE,
                TextAlign::Left,
                &t.text_1,
            );
            sfmt.clear();
            match m {
                SortColumn::Cpu if snap.is_some() => {
                    if en {
                        let _ = write!(sfmt, "{proc_count} processes running");
                    } else {
                        let _ = write!(sfmt, "{proc_count} 个进程在运行");
                    }
                }
                SortColumn::Memory if total_gb > 0.0 => {
                    if en {
                        let _ = write!(sfmt, "{used_gb:.1} / {total_gb:.0} GB");
                    } else {
                        let _ = write!(sfmt, "已用 {used_gb:.1} / {total_gb:.0} GB");
                    }
                }
                SortColumn::Gpu => {
                    if let Some(s) = snap {
                        if s.gpu_name.is_empty() {
                            let _ = write!(sfmt, "GPU");
                        } else {
                            let _ = write!(sfmt, "{}", s.gpu_name);
                        }
                    } else {
                        let _ = write!(sfmt, "GPU");
                    }
                }
                SortColumn::Net => {
                    if let Some((_, tx)) = net_rates {
                        let up = format_rate_unit_into(&mut fmt_buf, tx, ui.byte_unit);
                        if en {
                            let _ = write!(sfmt, "{up} up");
                        } else {
                            let _ = write!(sfmt, "上传 {up}");
                        }
                    }
                }
                _ => {}
            }
            let has_wave = cr.w >= 216.0;
            let wave_w = 72.0_f32;
            let note_w = if has_wave {
                (cr.w - 16.0 - wave_w - 14.0).max(20.0)
            } else {
                (cr.w - 32.0).max(20.0)
            };
            kit::draw_ellipsis(
                ui,
                sfmt.as_str(),
                Rect::new(cr.x + 16.0, cr.y + 62.0, note_w, 16.0),
                SMALL,
                TextAlign::Left,
                &t.text_3,
            );
            if has_wave {
                let wave_r = Rect::new(
                    cr.x + cr.w - wave_w - 10.0,
                    cr.y + cr.h - 34.0,
                    wave_w,
                    24.0,
                );
                let colr = alpha(t.ink, 0.45);
                let mut vals = [0.0_f32; 60];
                let n = match m {
                    SortColumn::Cpu => state.cpu_history.copy_values(&mut vals).len(),
                    SortColumn::Memory => state.mem_history.copy_values(&mut vals).len(),
                    SortColumn::Disk => state.disk_active_history.copy_values(&mut vals).len(),
                    SortColumn::Gpu => state.gpu_history.copy_values(&mut vals).len(),
                    SortColumn::Net => state.net_history.copy_values(&mut vals).len(),
                    _ => 0,
                };
                // `mem_history` stores percentage (0..100), not GB.
                let max = if m == SortColumn::Memory {
                    100.0_f32
                } else {
                    vals[..n].iter().copied().fold(20.0_f32, f32::max) * 1.12
                };
                draw_mini_wave(ui, wave_r, &vals[..n], max, 1.25, 0.10, colr);
            }
            if !on {
                ui.push_hit(cr, UiAction::SortBy(m));
            }
        }
        y += rows as f32 * card_h + (rows as f32 - 1.0) * gap + 12.0;
    }

    // ── Filter row ──────────────────────────────────────────────────────
    let (ready, counts) = ui.process_filter_counts(state);
    let [all, apps, background, system, high] = counts.map(|n| ready.then_some(n as u32));
    let tabs = [
        (tr("全部", "All"), all),
        (tr("应用", "Apps"), apps),
        (tr("后台", "Background"), background),
        (tr("系统", "System"), system),
        (tr("高占用", "High usage"), high),
    ];
    let sel_filter = match state.filter {
        ProcessFilter::All => 0,
        ProcessFilter::App => 1,
        ProcessFilter::Background => 2,
        ProcessFilter::System => 3,
        ProcessFilter::HighUsage => 4,
    };
    let filters = [
        ProcessFilter::All,
        ProcessFilter::App,
        ProcessFilter::Background,
        ProcessFilter::System,
        ProcessFilter::HighUsage,
    ];
    let row_h = 34.0_f32;
    let filter_bar = kit::selector_tabs(ui, inner_x, y, &tabs, sel_filter, |i| {
        UiAction::SetFilter(filters[i])
    });

    // Right-aligned cluster: [Back to live] [Search 224] [Columns].
    let columns_label = tr("视图", "View");
    let columns_tw = ui.painter.measure_text_width(columns_label, NSM_MED);
    let columns_w = (columns_tw + 48.0).ceil();
    let live_label = tr("回到实时", "Back to live");
    let live_w = if state.ctrl_frozen {
        kit::button_width(ui, live_label, None, false) + 8.0
    } else {
        0.0
    };
    let mut rx = inner_x + inner_w;
    let available = rx - filter_bar.x - filter_bar.w - 12.0 - columns_w - 8.0 - live_w;
    let (row_y, search_w) = if available >= 160.0 {
        (y, available.min(224.0))
    } else {
        (y + row_h + 8.0, 224.0)
    };
    {
        let bw = columns_w;
        let br = Rect::new(rx - bw, row_y, bw, row_h);
        let hov = kit::hovered(ui, br);
        let radius = crate::themes::neutral::tokens::RADIUS_CONTROL;
        if !t.high_contrast {
            ui.painter.draw_shadow_rounded_rect(br, radius, 0.16);
        }
        ui.painter
            .fill_rounded_rect(br, radius, &if hov { t.control_hover } else { t.control });
        ui.painter
            .stroke_rounded_rect(br, radius, 1.0, &t.control_line);
        draw_columns3(
            ui,
            Rect::new(br.x + 12.0, br.y + 9.0, 16.0, 16.0),
            &t.text_1,
        );
        ui.painter.draw_text(
            columns_label,
            Rect::new(br.x + 36.0, br.y, columns_tw + 4.0, br.h),
            NSM_MED,
            TextAlign::Left,
            &t.text_1,
        );
        ui.neutral.cols_anchor = br;
        ui.push_hit(br, UiAction::NeutralOpenColumnsMenu);
        rx -= bw + 8.0;
    }
    let search_r = Rect::new(rx - search_w, row_y, search_w, row_h);
    kit::text_box(
        ui,
        search_r,
        state.search_query.as_str(),
        tr("按名称或 PID 筛选", "Filter by name or PID"),
        crate::FocusedInput::Search,
        UiAction::FocusSearch,
        Some(UiAction::ClearSearch),
    );
    rx -= search_w + 8.0;
    if state.ctrl_frozen {
        let bw = live_w - 8.0;
        let br = Rect::new(rx - bw, row_y, bw, row_h);
        kit::button(
            ui,
            br,
            live_label,
            None,
            kit::ButtonTone::Standard,
            false,
            true,
            UiAction::NeutralBackToLive,
        );
    }
    y = row_y + row_h + 12.0;

    // ── Table card ──────────────────────────────────────────────────────
    let table_r = Rect::new(inner_x, y, main_w, (inner_bottom - y).max(80.0));
    ui.painter.fill_rounded_rect(table_r, RADIUS_CARD, &t.card);
    ui.painter
        .stroke_rounded_rect(table_r, RADIUS_CARD, 1.0, &t.card_line);

    let head_h = 40.0_f32;
    let table_inner = Rect::new(
        table_r.x + 1.0,
        table_r.y + 1.0,
        (table_r.w - 2.0).max(1.0),
        (table_r.h - 2.0).max(1.0),
    );
    let grid_w = table_inner.w;
    let fixed_w = CHECK_COL + 12.0 + 44.0 + kind_w + metrics_w;
    let name_w = (grid_w - fixed_w).max(60.0);
    let name_x = table_inner.x + CHECK_COL + 12.0;
    let kind_x = name_x + name_w;
    let metrics_x = kind_x + kind_w;
    let tail_x = metrics_x + metrics_w;

    // Visible rows (category headers collapse/expand like the other themes).
    let rh = {
        let base: f32 = match ui.row_density {
            0 => 30.0,
            2 => 42.0,
            _ => 36.0,
        };
        (base * ui.painter.font_scale()).round()
    };
    let gh = 34.0_f32;
    let mut total_h = 0.0_f32;
    for it in items {
        if it.category_header.is_some() {
            total_h += gh;
        } else {
            total_h += rh;
        }
    }
    let has_batch = !ui.neutral.checked.is_empty();
    let batch_h = if has_batch { 48.0 } else { 0.0 };
    let viewport = Rect::new(
        table_inner.x,
        table_inner.y + head_h,
        table_inner.w,
        (table_inner.h - head_h - batch_h).max(1.0),
    );
    let branch = ui.process_disclosure_layout(items, rh, state);
    let disclosure = branch.and(ui.proc_expand_anim.take());
    let extent = disclosure.as_ref().map_or(0.0, |d| d.layout_extent(branch));
    let scroll = kit::begin_scroll(ui, viewport, total_h + extent);
    ui.start_process_table_frame(viewport, scroll, branch.is_some());

    // Sticky header.
    {
        let hr = Rect::new(table_inner.x, table_inner.y, table_inner.w, head_h);
        ui.painter.fill_rounded_rect(
            Rect::new(hr.x, hr.y, hr.w, hr.h + 1.0),
            (RADIUS_CARD - 1.0).max(0.0),
            &t.card,
        );
        ui.painter.draw_line(
            hr.x,
            hr.y + hr.h - 0.5,
            hr.x + hr.w,
            hr.y + hr.h - 0.5,
            1.0,
            &t.border,
        );
        ui.painter
            .fill_rect(Rect::new(hr.x, hr.y + hr.h - 12.0, hr.w, 12.0), &t.card);

        let total = ui.neutral.batch_candidates.len();
        if total > 0 {
            let checked = ui.neutral.checked.len();
            let all = checked == total;
            let box_rect = Rect::new(hr.x + 5.0, hr.y, CHECK_COL, hr.h);
            draw_batch_checkbox(
                ui,
                box_rect,
                all,
                checked > 0 && !all,
                UiAction::NeutralSetAllChecked(!all),
            );
        }
        ui.painter.draw_text(
            tr("名称", "Name"),
            Rect::new(name_x + 4.0, hr.y, name_w - 8.0, hr.h),
            SMALL_MED,
            TextAlign::Left,
            &t.text_3,
        );
        if kind_col {
            ui.painter.draw_text(
                tr("类型", "Type"),
                Rect::new(kind_x, hr.y, kind_w - 8.0, hr.h),
                SMALL_MED,
                TextAlign::Left,
                &t.text_3,
            );
        }
        for (c, &m) in cols.iter().enumerate().take(n_cols) {
            let cr = Rect::new(metrics_x + c as f32 * col_w, hr.y, width_of(m), hr.h);
            let on = m == active;
            let hov = kit::hovered(ui, cr);
            let label = if m == SortColumn::Net {
                state
                    .latest
                    .as_ref()
                    .map_or(Default::default(), |s| s.summary.process_net_source)
                    .label()
            } else if m == SortColumn::Disk {
                state
                    .latest
                    .as_ref()
                    .map_or(Default::default(), |s| s.summary.process_io_source)
                    .label()
            } else {
                metric_label(m)
            };
            let lw = ui.painter.measure_text_width(label, SMALL_MED);
            let arrow_sz = 13.5_f32;
            let arrow_w = if on { arrow_sz + 3.0 } else { 0.0 };
            let right_pad = 14.0_f32;
            let tx = cr.x + cr.w - right_pad - lw;
            let col = if on || hov { t.text_1 } else { t.text_3 };
            if on {
                kit::draw_icon(
                    ui,
                    if state.sort_asc {
                        Icon::ArrowUp
                    } else {
                        Icon::ArrowDown
                    },
                    Rect::new(
                        (tx - arrow_w).round(),
                        cr.y + (hr.h - arrow_sz) * 0.5,
                        arrow_sz,
                        arrow_sz,
                    ),
                    t.text_1,
                );
            }
            ui.painter.draw_text(
                label,
                Rect::new(cr.x + 4.0, cr.y, (cr.w - 4.0 - right_pad).max(12.0), hr.h),
                SMALL_MED,
                TextAlign::Right,
                &col,
            );
            ui.push_hit(cr, UiAction::SortBy(m));
        }
    }

    let start = ui.context_titles.len();
    ui.context_titles
        .push_str(velt_core::i18n::strings().ui_processes.ctx_title_columns);
    ui.rclick_regions.push(RClickRegion {
        rect: Rect::new(table_inner.x, table_inner.y, table_inner.w, head_h),
        title: start..ui.context_titles.len(),
        target: ContextTarget::ProcessHeader,
    });
    // Rows.
    let selected_key = state.selected_process;
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let _clip = ui.painter.push_clip(viewport);
    let mut row_y = viewport.y - scroll;
    let mut branch_frame = crate::table_disclosure::BranchFrame::new(branch, viewport);
    let row_iter = crate::table_disclosure::process_paint_rows(items, disclosure.as_ref(), branch);
    for (index, it) in row_iter.enumerate() {
        let h = if it.category_header.is_some() { gh } else { rh };
        let frame = branch_frame.row(index, row_y, h);
        row_y += h;
        let ry = ui.process_motion.row(it, frame.y, h).round();
        if ry + h < viewport.y - 1.0 {
            continue;
        }
        if frame.y > viewport.y + viewport.h + 1.0 {
            if frame.suppress_hits {
                continue;
            }
            break;
        }
        if frame.opacity <= 0.0 || frame.crop.is_some_and(|r| r.h <= 0.0) {
            continue;
        }
        let _row_clip = frame.crop.map(|r| ui.painter.push_clip(r));
        let _opacity = frame.opacity_layer(&ui.painter);
        let checkpoint = frame.checkpoint(ui);
        if (ry - frame.y.round()).abs() >= 1.0 {
            ui.painter
                .fill_rect(Rect::new(table_inner.x, ry, table_inner.w, h), &t.card);
        }
        if let Some(header) = it.category_header {
            let hr = Rect::new(table_inner.x, ry, table_inner.w, gh);
            if kit::hovered(ui, hr) {
                ui.painter.fill_rect(hr, &t.subtle);
            }
            crate::components::widgets::draw_chevron_t(
                &ui.painter,
                Rect::new(hr.x + 12.0, hr.y + (gh - 12.0) * 0.5, 12.0, 12.0),
                frame.chevron.unwrap_or(f32::from(!header.collapsed)),
                t.text_2,
            );
            sfmt.clear();
            let _ = write!(sfmt, "{} ({})", header.category.label(), header.count);
            ui.painter.draw_text(
                sfmt.as_str(),
                Rect::new(hr.x + 30.0, hr.y, hr.w - 40.0, gh),
                SMALL_MED,
                TextAlign::Left,
                &t.text_2,
            );
            ui.push_hit(hr, UiAction::ToggleCategory(header.category));
            continue;
        }
        let row = &it.row;
        let rr = Rect::new(table_inner.x, ry, table_inner.w, rh);
        let identity = it.focus_key(state.mode);
        let is_selected = identity.is_some() && selected_key == identity;
        let hov = kit::hovered(ui, rr);
        let tree = !it.is_group_child && it.has_children;
        if is_selected {
            ui.painter.fill_rect(rr, &t.track);
        } else if hov {
            ui.painter.fill_rect(rr, &t.subtle);
        }
        ui.painter.draw_line(
            table_inner.x,
            rr.y + rr.h - 0.5,
            table_inner.x + table_inner.w,
            rr.y + rr.h - 0.5,
            1.0,
            &t.border,
        );

        // Row hit first so checkbox/pill/ellipsis pushed afterwards take
        // precedence (hit testing walks the stack in reverse).
        let title_start = ui.context_titles.len();
        let _ = write!(ui.context_titles, "{} · PID {}", row.name, row.pid);
        let title_end = ui.context_titles.len();
        if let Some(key) = identity {
            ui.push_hit(rr, UiAction::SelectProcess(key.0, key.1));
            ui.dbl_regions.push(DoubleClickRegion {
                rect: rr,
                action: if it.has_children {
                    if state.mode == velt_state::ViewMode::Pro && state.tree_view {
                        DoubleClickAction::ToggleTreeNode(row.pid)
                    } else {
                        DoubleClickAction::ToggleExpandGroup(row.pid)
                    }
                } else {
                    DoubleClickAction::OpenProInspectorInstance(row.pid, row.create_time)
                },
            });
            ui.rclick_regions.push(RClickRegion {
                rect: rr,
                title: title_start..title_end,
                target: ContextTarget::Process {
                    pid: row.pid,
                    create_time: row.create_time,
                    has_children: it.has_children,
                    is_expanded: it.is_expanded,
                    is_suspended: row.is_suspended,
                    has_exe: !row.exe_path.is_empty(),
                    has_window: !row.window_title.is_empty(),
                    is_watched: state.process_watch.is_watching_instance(
                        &row.exe_path,
                        row.pid,
                        row.create_time,
                    ),
                    is_explorer: row.name.eq_ignore_ascii_case("explorer.exe"),
                },
            });
        } else if it.has_children {
            // Expanded group header (`focus_key == None`): double-click row
            // (or single-click the count pill) collapses the group back cleanly
            // without a single-click toggle firing before the double-click.
            ui.dbl_regions.push(DoubleClickRegion {
                rect: rr,
                action: DoubleClickAction::ToggleExpandGroup(row.pid),
            });
            ui.rclick_regions.push(RClickRegion {
                rect: rr,
                title: title_start..title_end,
                target: ContextTarget::Process {
                    pid: row.pid,
                    create_time: row.create_time,
                    has_children: it.has_children,
                    is_expanded: it.is_expanded,
                    is_suspended: row.is_suspended,
                    has_exe: !row.exe_path.is_empty(),
                    has_window: !row.window_title.is_empty(),
                    is_watched: state.process_watch.is_watching_instance(
                        &row.exe_path,
                        row.pid,
                        row.create_time,
                    ),
                    is_explorer: row.name.eq_ignore_ascii_case("explorer.exe"),
                },
            });
        }

        if let Some(key) = batch_identity(it, state.mode, std::process::id()) {
            let checked = ui.neutral.checked.binary_search(&key).is_ok();
            let box_rect = Rect::new(rr.x + 5.0, rr.y, CHECK_COL, rr.h);
            draw_batch_checkbox(
                ui,
                box_rect,
                checked,
                false,
                UiAction::NeutralToggleChecked(key.0, key.1),
            );
        }

        // Name cell.
        let mut nx = name_x + if it.is_group_child { 32.0 } else { 4.0 };
        // Show each process's own icon, including expanded child processes.
        ui.draw_process_icon(
            row.icon_exe_path(),
            Rect::new(nx, (rr.y + (rh - 16.0) * 0.5).round(), 16.0, 16.0),
        );
        nx += 16.0 + 10.0;
        let avail = (kind_x - nx - 6.0).max(20.0);
        // Reserve space for the group count pill / eco leaf / suspended label.
        let mut right_reserve = 0.0_f32;
        if !it.is_group_child && row.is_efficiency_mode {
            right_reserve += 13.0 + 8.0;
        }
        if !it.is_group_child && row.is_suspended {
            let sw = ui
                .painter
                .measure_text_width(tr("已挂起", "Suspended"), SMALL);
            right_reserve += sw + 8.0;
        }
        let (pill_w, count_tw) = if tree {
            let cw = ui
                .painter
                .measure_text_width(
                    {
                        sfmt.clear();
                        let _ = write!(sfmt, "{}", row.child_count);
                        sfmt.as_str()
                    },
                    SMALL,
                )
                .ceil();
            // Generous padding so 1-, 2-, and 3-digit counts never trim to "..".
            ((7.0 + cw + 4.0 + 11.0 + 5.0).max(32.0), cw + 4.0)
        } else {
            (0.0, 0.0)
        };
        if tree {
            right_reserve += pill_w + 8.0;
        }
        let name_avail = (avail - right_reserve).max(20.0);
        #[cfg(feature = "plus")]
        let ppl_badge = ui
            .process_protection(row.pid, row.create_time)
            .and_then(|prot| crate::plus::pages::protection_badge(&prot));
        #[cfg(feature = "plus")]
        let ppl_w = ppl_badge.map_or(0.0, |badge| {
            crate::plus::pages::protection_badge_width(ui, badge, SMALL)
        });
        #[cfg(feature = "plus")]
        let name_avail = if ppl_badge.is_some() {
            (name_avail - ppl_w - 8.0).max(20.0)
        } else {
            name_avail
        };
        let display_name = if row.child_count > 1 && !it.is_group_child {
            row.group_display_name()
        } else if it.is_group_child {
            row.subprocess_role.map_or(row.name.as_str(), |r| r.label())
        } else {
            row.name.as_str()
        };
        let name_col = if row.is_suspended {
            alpha(
                if it.is_group_child {
                    t.text_2
                } else {
                    t.text_1
                },
                0.55,
            )
        } else if it.is_group_child {
            t.text_2
        } else {
            t.text_1
        };
        kit::draw_ellipsis(
            ui,
            display_name,
            Rect::new(nx, rr.y, name_avail, rh),
            if it.is_group_child { NSM } else { NSM_MED },
            TextAlign::Left,
            &name_col,
        );
        let name_drawn_w = ui
            .painter
            .measure_text_width(display_name, if it.is_group_child { NSM } else { NSM_MED })
            .min(name_avail);
        let mut px = nx + name_drawn_w + 8.0;
        #[cfg(feature = "plus")]
        if let Some(badge) = ppl_badge {
            let br = Rect::new(px, (rr.y + (rh - 16.0) * 0.5).round(), ppl_w, 16.0);
            crate::plus::pages::draw_protection_badge(ui, br, badge, SMALL);
            px += ppl_w + 8.0;
        }
        if tree {
            let pr = Rect::new(px, (rr.y + (rh - 20.0) * 0.5).round(), pill_w, 20.0);
            ui.painter.fill_rounded_rect(pr, 6.0, &t.card);
            ui.painter.stroke_rounded_rect(pr, 6.0, 1.5, &t.border);
            sfmt.clear();
            let _ = write!(sfmt, "{}", row.child_count);
            ui.painter.draw_text(
                sfmt.as_str(),
                Rect::new(pr.x + 7.0, pr.y, count_tw, pr.h),
                SMALL,
                TextAlign::Left,
                &t.text_3,
            );
            crate::components::widgets::draw_chevron_t(
                &ui.painter,
                Rect::new(pr.x + pr.w - 15.0, pr.y + 4.5, 11.0, 11.0),
                frame.chevron.unwrap_or(f32::from(it.is_expanded)),
                if it.is_expanded { t.text_1 } else { t.text_3 },
            );
            ui.push_hit(pr, UiAction::ToggleExpandPid(row.pid));
            px += pill_w + 8.0;
        }
        if !it.is_group_child && row.is_efficiency_mode {
            kit::draw_icon(
                ui,
                Icon::Glyph(UiGlyph::Leaf),
                Rect::new(px, (rr.y + (rh - 13.0) * 0.5).round(), 13.0, 13.0),
                t.text_3,
            );
            px += 13.0 + 8.0;
        }
        if !it.is_group_child && row.is_suspended {
            ui.painter.draw_text(
                tr("已挂起", "Suspended"),
                Rect::new(px, rr.y, 60.0, rh),
                SMALL,
                TextAlign::Left,
                &t.text_3,
            );
        }

        // Kind / child pid column.
        if kind_col {
            sfmt.clear();
            if it.is_group_child {
                let _ = write!(sfmt, "{}", row.pid);
            } else {
                let _ = write!(sfmt, "{}", kind_label(row));
            }
            ui.painter.draw_text(
                sfmt.as_str(),
                Rect::new(kind_x, rr.y, kind_w - 8.0, rh),
                SMALL,
                TextAlign::Left,
                &t.text_3,
            );
        }

        // Metric cells (`.nx-cell`).
        for (c, &m) in cols.iter().enumerate().take(n_cols) {
            let cr = Rect::new(metrics_x + c as f32 * col_w, rr.y, width_of(m), rh);
            let txt = format_cell(ui, row, m, &mut fmt_buf);
            let l = row_load(m, row).clamp(0.0, 1.0);
            let l = if let Some(metric) = crate::process_motion::metric_index(m) {
                ui.process_motion.heat(it, metric, l)
            } else {
                l
            };
            let tw = ui.painter.measure_text_width(txt, NSM);
            let cell_w = (tw + 14.0).max(68.0).min(cr.w - 10.0);
            let cell = Rect::new(
                cr.x + cr.w - 8.0 - cell_w,
                (rr.y + (rh - 22.0) * 0.5).round(),
                cell_w,
                22.0,
            );
            let alpha_bg = l * 0.12;
            if alpha_bg > 0.001 {
                ui.painter
                    .fill_rounded_rect(cell, 6.0, &alpha(t.ink, alpha_bg));
            }
            let fg = mix(t.text_3, t.ink, 0.45 + 0.55 * l);
            ui.painter.draw_text(
                txt,
                Rect::new(cell.x, cell.y, (cell.w - 6.0).max(10.0), cell.h),
                NSM,
                TextAlign::Right,
                &fg,
            );
        }

        // Tail ellipsis button (visible on hover / selected rows).
        let ell_r = Rect::new(tail_x + 8.0, (rr.y + (rh - 28.0) * 0.5).round(), 28.0, 28.0);
        if (hov || is_selected) && (identity.is_some() || it.has_children) {
            let eh = kit::hovered(ui, ell_r);
            if eh {
                ui.painter.fill_rounded_rect(ell_r, 6.0, &t.track);
            }
            kit::draw_icon(
                ui,
                Icon::Dots,
                Rect::new(ell_r.x + 6.5, ell_r.y + 6.5, 15.0, 15.0),
                if eh { t.text_1 } else { t.text_3 },
            );
            ui.push_hit(ell_r, UiAction::OpenProcessMenu(row.pid, row.create_time));
        }

        if let Some(checkpoint) = checkpoint {
            ui.discard_table_hits(checkpoint);
        }
    }

    ui.proc_expand_anim = disclosure;
    ui.process_motion.end();
    // Empty state.
    if items.is_empty() {
        ui.painter.draw_text(
            tr("没有匹配的进程", "No matching processes"),
            Rect::new(table_r.x, viewport.y + 56.0, table_r.w, 24.0),
            NSM,
            TextAlign::Center,
            &t.text_3,
        );
        let l = tr("清除筛选", "Clear filters");
        let bw = (ui.painter.measure_text_width(l, NSM_MED) + 24.0).ceil();
        let br = Rect::new(
            table_r.x + (table_r.w - bw) * 0.5,
            viewport.y + 92.0,
            bw,
            34.0,
        );
        kit::button(
            ui,
            br,
            l,
            None,
            kit::ButtonTone::Standard,
            false,
            true,
            UiAction::NeutralClearFilters,
        );
    }
    drop(_clip);
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
    if has_batch {
        draw_batch_toolbar(
            ui,
            Rect::new(
                table_inner.x,
                viewport.y + viewport.h,
                table_inner.w,
                batch_h,
            ),
        );
    }

    // ── Inspector: side card or right overlay drawer ────────────────────
    // The shared drawer also borrows this scratch buffer.
    ui.fmt_buf = fmt_buf;
    if show_drawer {
        if side {
            let card_r = Rect::new(inner_x + main_w + aside_gap, table_r.y, aside_w, table_r.h);
            ui.painter.fill_rounded_rect(card_r, RADIUS_CARD, &t.card);
            ui.painter
                .stroke_rounded_rect(card_r, RADIUS_CARD, 1.0, &t.card_line);
            let inner_card = Rect::new(
                card_r.x + 1.0,
                card_r.y + 1.0,
                (card_r.w - 2.0).max(1.0),
                (card_r.h - 2.0).max(1.0),
            );
            let _dclip = ui.painter.push_clip(inner_card);
            ui.draw_pro_drawer(inner_card, state, items);
        } else {
            // Overlay drawer anchored flush to the right & full height of the
            // page content area, with a click-to-dismiss scrim behind it.
            let scrim_a = if t.mode == crate::ThemeMode::Dark {
                0.34
            } else {
                0.18
            };
            ui.painter.fill_rect(
                area,
                &windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: scrim_a,
                },
            );
            ui.push_hit(area, UiAction::CloseDrawer);

            let dw = 376.0_f32.min((area.w * 0.82).max(280.0)).min(area.w);
            let card_r = Rect::new(area.x + area.w - dw, area.y, dw, area.h.max(80.0));
            // Absorb clicks inside the drawer so they don't dismiss via scrim.
            ui.push_hit(card_r, UiAction::None);
            let _dclip = ui.painter.push_clip(card_r);
            ui.draw_pro_drawer(card_r, state, items);
            // Left hairline border matching Neutral surface elevation.
            ui.painter.draw_line(
                card_r.x + 0.5,
                card_r.y,
                card_r.x + 0.5,
                card_r.y + card_r.h,
                1.0,
                &t.border,
            );
        }
    }
}

/// In grouped mode a summary represents a group, not the representative's
/// process instance. Expand the group to check its concrete children.
fn batch_identity(
    it: &ProcessListItem,
    mode: velt_state::ViewMode,
    own_pid: u32,
) -> Option<(u32, i64)> {
    if mode == velt_state::ViewMode::Normal && it.has_children {
        return None;
    }
    it.focus_key(mode)
        .filter(|&(pid, ct)| pid > 4 && pid != own_pid && ct > 0)
}

impl super::state::NeutralState {
    pub(crate) fn update_batch_candidates(
        &mut self,
        mode: velt_state::ViewMode,
        items: &[ProcessListItem],
    ) {
        let own_pid = std::process::id();
        self.batch_candidates.clear();
        self.batch_candidates.extend(
            items
                .iter()
                .filter_map(|item| batch_identity(item, mode, own_pid)),
        );
        self.batch_candidates.sort_unstable();
        self.batch_candidates.dedup();
        self.checked
            .retain(|key| self.batch_candidates.binary_search(key).is_ok());
    }
}

fn draw_batch_checkbox(ui: &mut VeltUi, hit: Rect, on: bool, mixed: bool, action: UiAction) {
    let t = ui.theme;
    let r = Rect::new(
        (hit.x + (hit.w - 15.0) * 0.5).round(),
        (hit.y + (hit.h - 15.0) * 0.5).round(),
        15.0,
        15.0,
    );
    let hovered = kit::hovered(ui, hit);
    let fill = if on || mixed {
        t.accent
    } else if hovered {
        t.control_hover
    } else {
        t.control
    };
    ui.painter.fill_rounded_rect(r, 4.0, &fill);
    if !on && !mixed || t.high_contrast {
        ui.painter.stroke_rounded_rect(r, 4.0, 1.0, &t.text_3);
    }
    if on {
        kit::draw_icon(
            ui,
            Icon::Check,
            Rect::new(r.x + 2.0, r.y + 2.0, 11.0, 11.0),
            t.accent_inv,
        );
    } else if mixed {
        ui.painter.draw_line(
            r.x + 4.0,
            r.y + 7.5,
            r.x + 11.0,
            r.y + 7.5,
            1.5,
            &t.accent_inv,
        );
    }
    ui.push_hit(hit, action);
}

fn draw_batch_toolbar(ui: &mut VeltUi, area: Rect) {
    let t = ui.theme;
    let p = if ui.motion_enabled {
        ui.neutral.batch_anim.max(0.18)
    } else {
        1.0
    };
    let count = ui.neutral.checked.len();
    let mut label = kit::StackFmt::<48>::new();
    let _ = if kit::is_en() {
        write!(label, "{count} selected")
    } else {
        write!(label, "已选 {count} 项")
    };
    let clear = tr("清除选择", "Clear selection");
    let eco = tr("效率模式", "Efficiency mode");
    let end = tr("结束任务", "End tasks");
    let clear_w = kit::button_width(ui, clear, None, true);
    let eco_w = kit::button_width(ui, eco, None, true);
    let end_w = kit::button_width(ui, end, None, true);
    let count_w = ui.painter.measure_text_width(label.as_str(), SMALL_MED) + 2.0;
    let compact = count_w + clear_w + eco_w + end_w + 48.0 > area.w;
    let clear_w = if compact { 30.0 } else { clear_w };
    let eco_w = if compact { 32.0 } else { eco_w };
    let w = (count_w + clear_w + eco_w + end_w + 38.0).min(area.w - 8.0);
    let y = area.y + 6.0 + (1.0 - p) * 5.0;
    let bar = Rect::new(area.x + (area.w - w) * 0.5, y, w, 36.0);
    ui.painter.draw_line(
        area.x,
        area.y + 0.5,
        area.x + area.w,
        area.y + 0.5,
        1.0,
        &t.border,
    );
    ui.painter.fill_rounded_rect(bar, 9.0, &t.raised);
    ui.painter.stroke_rounded_rect(bar, 9.0, 1.0, &t.card_line);
    let end_r = Rect::new(bar.x + bar.w - 5.0 - end_w, y + 4.0, end_w, 28.0);
    let eco_r = Rect::new(end_r.x - 5.0 - eco_w, end_r.y, eco_w, end_r.h);
    let clear_r = Rect::new(eco_r.x - 5.0 - clear_w, end_r.y, clear_w, end_r.h);
    kit::draw_ellipsis(
        ui,
        label.as_str(),
        Rect::new(bar.x + 11.0, y, (clear_r.x - bar.x - 14.0).max(1.0), bar.h),
        SMALL_MED,
        TextAlign::Left,
        &t.text_1,
    );
    kit::button(
        ui,
        clear_r,
        if compact { "" } else { clear },
        compact.then_some(Icon::Close),
        kit::ButtonTone::Subtle,
        true,
        true,
        UiAction::NeutralClearChecked,
    );
    kit::button(
        ui,
        eco_r,
        if compact { "" } else { eco },
        compact.then_some(Icon::Glyph(UiGlyph::Leaf)),
        kit::ButtonTone::Standard,
        true,
        true,
        UiAction::NeutralBatchEfficiency,
    );
    kit::button(
        ui,
        end_r,
        end,
        None,
        kit::ButtonTone::Danger,
        true,
        true,
        UiAction::NeutralBatchEnd,
    );
}

impl VeltUi {
    fn on_neutral_processes(&self) -> bool {
        self.is_neutral() && self.active_tab == crate::ActiveTab::Processes
    }

    pub fn neutral_toggle_checked(&mut self, state: &AppState, key: (u32, i64)) {
        if !self.on_neutral_processes() {
            return;
        }
        if self.neutral.batch_candidates.binary_search(&key).is_ok() {
            match self.neutral.checked.binary_search(&key) {
                Ok(pos) => {
                    self.neutral.checked.remove(pos);
                }
                Err(pos) if state.is_process_live(key) => self.neutral.checked.insert(pos, key),
                Err(_) => {}
            }
        }
    }

    pub fn neutral_select_all(&mut self, state: &AppState, all: bool) {
        if !self.on_neutral_processes() {
            return;
        }
        self.neutral.checked.clear();
        if all {
            self.neutral.checked.extend(
                self.neutral
                    .batch_candidates
                    .iter()
                    .copied()
                    .filter(|&key| state.is_process_live(key)),
            );
        }
    }

    pub fn neutral_clear_checked(&mut self) {
        self.neutral.checked.clear();
    }

    pub fn refresh_neutral_batch_scope(&mut self, state: &AppState) {
        if self.on_neutral_processes() {
            self.prepare_process_items(state);
        }
    }

    pub fn neutral_checked(&self) -> &[(u32, i64)] {
        if self.on_neutral_processes() {
            &self.neutral.checked
        } else {
            &[]
        }
    }
    pub fn neutral_toggle_column(&mut self, bit: u8) {
        if bit < 2 {
            self.neutral.cols_off ^= 1u8 << bit;
        }
    }

    pub fn open_neutral_columns_menu(&mut self, mode: velt_state::ViewMode) {
        let anchor = self.neutral.cols_anchor;
        if anchor.w <= 0.0 {
            return;
        }
        let active = self.neutral.cols_sort;
        let mut items = Vec::with_capacity(12);
        let grouped = mode == velt_state::ViewMode::Normal;
        items.push(ContextMenuItem::action(
            if grouped {
                tr("显示单个进程", "Show each process")
            } else {
                tr("按应用分组", "Group by app")
            },
            "",
            true,
            false,
            false,
            UiAction::SetMode(if grouped {
                velt_state::ViewMode::Pro
            } else {
                velt_state::ViewMode::Normal
            }),
        ));
        for m in COLS {
            let action = match m {
                SortColumn::Cpu => UiAction::NeutralToggleColumn(0),
                SortColumn::Memory => UiAction::NeutralToggleColumn(1),
                SortColumn::Disk => UiAction::ToggleProcCol(2),
                SortColumn::Net => UiAction::ToggleProcCol(3),
                SortColumn::Gpu => UiAction::ToggleProcCol(1),
                SortColumn::Threads => UiAction::ToggleProcCol(4),
                _ => continue,
            };
            let checked = column_enabled(self, m);
            items.push(ContextMenuItem::action(
                metric_label(m),
                if checked { "✓" } else { "" },
                !checked || m != active || !matches!(m, SortColumn::Cpu | SortColumn::Memory),
                false,
                false,
                action,
            ));
        }
        items.push(ContextMenuItem::action(
            tr("树视图", "Tree view"),
            "",
            true,
            false,
            false,
            UiAction::ToggleTreeView,
        ));
        items.push(ContextMenuItem::action(
            tr("只看异常", "Only anomalies"),
            "",
            true,
            false,
            false,
            UiAction::ToggleLeakFilter,
        ));
        items.push(ContextMenuItem::action(
            tr("暂停更新", "Pause updates"),
            "",
            true,
            false,
            false,
            UiAction::TogglePause,
        ));
        items.push(ContextMenuItem::action(
            tr("导出为 CSV…", "Export to CSV..."),
            "",
            true,
            false,
            false,
            UiAction::ExportCsv(crate::ActiveTab::Processes),
        ));
        items.push(ContextMenuItem::action(
            tr("重启资源管理器", "Restart Explorer"),
            "",
            true,
            false,
            false,
            UiAction::RequestRestartExplorer,
        ));
        self.context_menu = ContextMenuState {
            open: true,
            x: anchor.x + anchor.w,
            y: anchor.y + anchor.h + 6.0,
            title: tr("进程视图", "Process view").to_owned(),
            anchor: None,
            preferred_width: None,
            items,
            active_submenu: None,
            submenu_rect: None,
            submenu_scroll_y: 0.0,
            submenu_anchor: None,
        };
        self.context_menu_scroll = 0.0;
        self.menu_progress = if self.motion_enabled { 0.05 } else { 1.0 };
    }
}
