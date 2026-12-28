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

const COLS: [SortColumn; 5] = [
    SortColumn::Cpu,
    SortColumn::Memory,
    SortColumn::Disk,
    SortColumn::Net,
    SortColumn::Gpu,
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
        | SortColumn::Gpu => state.sort,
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
        _ => "",
    }
}

fn col_bit(col: SortColumn) -> u8 {
    match col {
        SortColumn::Cpu => 0,
        SortColumn::Memory => 1,
        SortColumn::Disk => 2,
        SortColumn::Net => 3,
        SortColumn::Gpu => 4,
        _ => 7,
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
        SortColumn::Gpu => {
            let _ = write!(buf, "{:.1}%", row.gpu_percent);
            buf.as_str()
        }
        SortColumn::Memory => format_mem_unit_into(buf, row.memory_bytes, ui.byte_unit),
        SortColumn::Disk => format_rate_unit_into(buf, row.disk_bytes_per_sec, ui.byte_unit),
        SortColumn::Net => format_rate_unit_into(buf, row.net_bps, ui.byte_unit),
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
    } else {
        let y = r.y + r.h * 0.5;
        ui.painter.draw_line(r.x, y, r.x + r.w, y, line_w, &stroke);
    }
}

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect, items: &[ProcessListItem]) {
    let t = ui.theme;
    let en = kit::is_en();
    let h = ui.height;
    let active = metric_col(state);
    ui.neutral.cols_sort = active;
    let inspect = ui.drawer_open;
    let selected = state.selected_process;
    let show_drawer = inspect && selected.is_some();

    // ── Page header: title + process command buttons ────────────────────
    let content_y = kit::page_header(ui, area, tr("进程", "Processes"), None, 34.0);
    let pro = state.mode == velt_state::ViewMode::Pro;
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
        // Details button: toggles the shared Pro ("one by one") view mode.
        let hov = kit::hovered(ui, det_r);
        let radius = crate::themes::neutral::tokens::RADIUS_CONTROL;
        let bg = if pro {
            t.track
        } else if hov {
            t.control_hover
        } else {
            t.control
        };
        ui.painter.draw_shadow_rounded_rect(det_r, radius, 0.16);
        ui.painter.fill_rounded_rect(det_r, radius, &bg);
        ui.painter
            .stroke_rounded_rect(det_r, radius, 1.0, &t.control_line);
        draw_panel_right(
            ui,
            Rect::new(det_r.x + 12.0, det_r.y + 9.0, 16.0, 16.0),
            &t.text_1,
        );
        ui.painter.draw_text(
            det_label,
            Rect::new(det_r.x + 36.0, det_r.y, det_tw + 4.0, det_r.h),
            NSM_MED,
            TextAlign::Left,
            &t.text_1,
        );
        ui.push_hit(
            det_r,
            if pro {
                UiAction::SetMode(velt_state::ViewMode::Normal)
            } else {
                UiAction::SetMode(velt_state::ViewMode::Pro)
            },
        );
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
    let side = inner_w >= 1120.0;
    // Only reserve the side inspector column while the details inspector is
    // actually open and the content area is wide enough for a clean split.
    let aside_w = if side && show_drawer { 376.0 } else { 0.0 };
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
            let br = Rect::new(inner_x, y, main_w, 32.0);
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

    let cols_visible = {
        let mut arr = [SortColumn::Cpu; 5];
        let mut n = 0usize;
        for &m in &COLS {
            let off = (ui.neutral.cols_off & (1u8 << col_bit(m))) != 0;
            let rule = if main_w < 540.0 {
                false
            } else if main_w < 780.0 || tight {
                m == SortColumn::Cpu || m == SortColumn::Memory
            } else {
                true
            };
            if m == active || (!off && rule) {
                arr[n] = m;
                n += 1;
            }
        }
        (arr, n)
    };
    let (cols, n_cols) = cols_visible;
    let kind_col = main_w >= 720.0 && !tight;

    let mut fmt_buf = std::mem::take(&mut ui.fmt_buf);
    let mut sfmt = kit::StackFmt::<160>::new();

    // ── Metric cards ────────────────────────────────────────────────────
    let show_cards = h >= 620.0;
    if show_cards {
        let four = main_w >= 680.0;
        let grid_cols = if four { 4 } else { 2 };
        let gap = 12.0_f32;
        let card_w = ((main_w - gap * (grid_cols - 1) as f32) / grid_cols as f32).max(80.0);
        let card_h = 92.0_f32;
        let rows = if four { 1 } else { 2 };
        let snap = state.latest.as_ref().map(|s| &s.summary);
        let total_gb = snap
            .map(|s| s.memory_total_bytes as f64 / 1_073_741_824.0)
            .unwrap_or(0.0);
        let used_gb = snap
            .map(|s| s.memory_used_bytes as f64 / 1_073_741_824.0)
            .unwrap_or(0.0);
        let cpu_rate = snap.and_then(|s| s.cpu_rate()).unwrap_or(0.0);
        let gpu_pct = snap.map(|s| s.gpu_utilization_percent).unwrap_or(0.0);
        let net_rates = snap.and_then(|s| s.network_rates());
        let (rx, tx) = net_rates.unwrap_or((0, 0));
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
                SortColumn::Memory => {
                    let pct = if total_gb > 0.0 {
                        (used_gb / total_gb) * 100.0
                    } else {
                        0.0
                    };
                    let _ = write!(sfmt, "{pct:.0}%");
                }
                SortColumn::Cpu => {
                    let _ = write!(sfmt, "{cpu_rate:.1}%");
                }
                SortColumn::Gpu => {
                    let _ = write!(sfmt, "{gpu_pct:.1}%");
                }
                SortColumn::Net => {
                    let _ = write!(
                        sfmt,
                        "{}",
                        format_rate_unit_into(&mut fmt_buf, rx.saturating_add(tx), ui.byte_unit)
                    );
                }
                _ => {}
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
                SortColumn::Cpu => {
                    if en {
                        let _ = write!(sfmt, "{proc_count} processes running");
                    } else {
                        let _ = write!(sfmt, "{proc_count} 个进程在运行");
                    }
                }
                SortColumn::Memory => {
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
                    let up = format_rate_unit_into(&mut fmt_buf, tx, ui.byte_unit);
                    sfmt.clear();
                    if en {
                        let _ = write!(sfmt, "{up} up");
                    } else {
                        let _ = write!(sfmt, "上传 {up}");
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
                    SortColumn::Gpu => state.active_gpu_history().copy_values(&mut vals).len(),
                    SortColumn::Net => state
                        .active_net_history()
                        .map(|h| h.rx.copy_values(&mut vals).len())
                        .unwrap_or(0),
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
    let count_kind = |f: ProcessFilter| -> u32 {
        let snap = state.latest.as_ref();
        snap.map(|s| {
            s.processes
                .iter()
                .filter(|p| match f {
                    ProcessFilter::All => true,
                    ProcessFilter::App => p.group == velt_core::ProcessGroup::App,
                    ProcessFilter::Background => p.group == velt_core::ProcessGroup::Background,
                    ProcessFilter::System => {
                        p.category == velt_core::ProcessCategory::Windows
                            || p.group == velt_core::ProcessGroup::System
                    }
                    ProcessFilter::HighUsage => {
                        p.cpu_percent >= 3.0 || p.private_working_set >= 512 * 1024 * 1024
                    }
                })
                .count() as u32
        })
        .unwrap_or(0)
    };
    let tabs: [(&str, Option<u32>); 5] = [
        (tr("全部", "All"), Some(count_kind(ProcessFilter::All))),
        (tr("应用", "Apps"), Some(count_kind(ProcessFilter::App))),
        (
            tr("后台", "Background"),
            Some(count_kind(ProcessFilter::Background)),
        ),
        (
            tr("系统", "System"),
            Some(count_kind(ProcessFilter::System)),
        ),
        (
            tr("高占用", "High usage"),
            Some(count_kind(ProcessFilter::HighUsage)),
        ),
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
    let row_y = y;
    let row_h = 34.0_f32;
    kit::selector_tabs(ui, inner_x, row_y, &tabs, sel_filter, |i| {
        UiAction::SetFilter(filters[i])
    });

    // Right-aligned cluster: [Back to live] [Search 224] [Columns].
    let mut rx = inner_x + main_w;
    let col_btn_w = if main_w >= 620.0 {
        let l = tr("列", "Columns");
        let tw = ui.painter.measure_text_width(l, NSM_MED);
        let bw = (tw + 16.0 + 8.0 + 24.0).ceil();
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
            l,
            Rect::new(br.x + 36.0, br.y, tw + 4.0, br.h),
            NSM_MED,
            TextAlign::Left,
            &t.text_1,
        );
        ui.neutral.cols_anchor = br;
        ui.push_hit(br, UiAction::NeutralOpenColumnsMenu);
        rx -= bw + 8.0;
        bw
    } else {
        0.0
    };
    let _ = col_btn_w;
    let search_w = 224.0_f32.min((main_w * 0.45).max(140.0));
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
        let l = tr("回到实时", "Back to live");
        let tw = ui.painter.measure_text_width(l, NSM_MED);
        let bw = (tw + 24.0).ceil();
        let br = Rect::new(rx - bw, row_y, bw, row_h);
        kit::button(
            ui,
            br,
            l,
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
    let col_w = 96.0_f32;
    let kind_w = if kind_col { 84.0 } else { 0.0 };
    let fixed_w = 12.0 + 44.0 + kind_w + n_cols as f32 * col_w;
    let name_w = (grid_w - fixed_w).max(60.0);
    let name_x = table_inner.x + 12.0;
    let kind_x = name_x + name_w;
    let metrics_x = kind_x + kind_w;
    let tail_x = metrics_x + n_cols as f32 * col_w;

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
    let viewport = Rect::new(
        table_inner.x,
        table_inner.y + head_h,
        table_inner.w,
        (table_inner.h - head_h).max(1.0),
    );
    let scroll = kit::begin_scroll(ui, viewport, total_h);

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
            let cr = Rect::new(metrics_x + c as f32 * col_w, hr.y, col_w, hr.h);
            let on = m == active;
            let hov = kit::hovered(ui, cr);
            let label = metric_label(m);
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

    // Rows.
    let selected_key = state.selected_process;
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let _clip = ui.painter.push_clip(viewport);
    let mut row_y = viewport.y - scroll;
    for it in items {
        if let Some(header) = it.category_header {
            if row_y + gh < viewport.y - 1.0 {
                row_y += gh;
                continue;
            }
            if row_y > viewport.y + viewport.h + 1.0 {
                break;
            }
            let hr = Rect::new(table_inner.x, row_y.round(), table_inner.w, gh);
            if kit::hovered(ui, hr) {
                ui.painter.fill_rect(hr, &t.subtle);
            }
            kit::draw_icon(
                ui,
                if header.collapsed {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                },
                Rect::new(hr.x + 12.0, hr.y + (gh - 12.0) * 0.5, 12.0, 12.0),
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
            row_y += gh;
            continue;
        }
        if row_y + rh < viewport.y - 1.0 {
            row_y += rh;
            continue;
        }
        if row_y > viewport.y + viewport.h + 1.0 {
            break;
        }
        let row = &it.row;
        let ry = row_y.round();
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
        } else {
            ui.push_hit(rr, UiAction::SelectProcess(row.pid, row.create_time));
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
        let display_name = if it.is_group_child {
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
            kit::draw_icon(
                ui,
                if it.is_expanded {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                Rect::new(pr.x + pr.w - 15.0, pr.y + 4.5, 11.0, 11.0),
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
            let cr = Rect::new(metrics_x + c as f32 * col_w, rr.y, col_w, rh);
            let txt = format_cell(ui, row, m, &mut fmt_buf);
            let l = row_load(m, row).clamp(0.0, 1.0);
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
        if hov || is_selected {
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
            ui.push_hit(
                ell_r,
                if let Some(key) = identity {
                    UiAction::SelectProcess(key.0, key.1)
                } else {
                    UiAction::SelectProcess(row.pid, row.create_time)
                },
            );
        }

        row_y += rh;
    }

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

    // ── Inspector: side card or right overlay drawer ────────────────────
    let show_drawer = inspect && selected.is_some();
    if show_drawer {
        if side {
            let card_r = Rect::new(
                inner_x + main_w + aside_gap,
                inner_y,
                aside_w,
                (inner_bottom - inner_y).max(80.0),
            );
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

    ui.fmt_buf = fmt_buf;
}

/// Open the neutral column-visibility menu anchored under the "Columns" button.
impl VeltUi {
    pub fn neutral_toggle_checked(&mut self, pid: u32, created: i64) {
        let list = &mut self.neutral.checked;
        if let Some(pos) = list.iter().position(|&(p, c)| p == pid && c == created) {
            list.remove(pos);
        } else {
            list.push((pid, created));
        }
    }

    pub fn neutral_select_all(&mut self, all: bool, samples: &[velt_core::ProcessSample]) {
        self.neutral.checked.clear();
        if all {
            let list = &mut self.neutral.checked;
            for p in samples {
                if !list
                    .iter()
                    .any(|&(pid, ct)| pid == p.pid && ct == p.create_time)
                {
                    list.push((p.pid, p.create_time));
                }
            }
        }
    }

    pub fn neutral_clear_checked(&mut self) {
        self.neutral.checked.clear();
    }

    pub fn neutral_take_checked(&mut self) -> Vec<(u32, i64)> {
        std::mem::take(&mut self.neutral.checked)
    }

    pub fn neutral_toggle_column(&mut self, bit: u8) {
        if bit < 8 {
            self.neutral.cols_off ^= 1u8 << bit;
        }
    }

    pub fn open_neutral_columns_menu(&mut self) {
        let anchor = self.neutral.cols_anchor;
        if anchor.w <= 0.0 {
            return;
        }
        let active = self.neutral.cols_sort;
        let off = self.neutral.cols_off;
        let en = kit::is_en();
        let mut items = Vec::with_capacity(10);
        for (idx, &m) in COLS.iter().enumerate() {
            let checked = (off & (1u8 << idx)) == 0;
            let label: &'static str = match (idx, checked, en) {
                (0, true, _) => "✓ CPU",
                (0, false, _) => "CPU",
                (1, true, false) => "✓ 内存",
                (1, true, true) => "✓ Memory",
                (1, false, false) => "内存",
                (1, false, true) => "Memory",
                (2, true, false) => "✓ 磁盘",
                (2, true, true) => "✓ Disk",
                (2, false, false) => "磁盘",
                (2, false, true) => "Disk",
                (3, true, false) => "✓ 网络",
                (3, true, true) => "✓ Network",
                (3, false, false) => "网络",
                (3, false, true) => "Network",
                (_, true, _) => "✓ GPU",
                (_, false, _) => "GPU",
            };
            items.push(ContextMenuItem::action(
                label,
                "",
                m != active,
                false,
                false,
                UiAction::NeutralToggleColumn(idx as u8),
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
            title: tr("显示列", "Columns").to_owned(),
            anchor: None,
            items,
            active_submenu: None,
            submenu_rect: None,
            submenu_scroll_y: 0.0,
            submenu_anchor: None,
        };
        self.context_menu_scroll = 0.0;
        self.menu_progress = 0.05;
    }
}
