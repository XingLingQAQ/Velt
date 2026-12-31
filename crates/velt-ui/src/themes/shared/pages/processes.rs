//! Fluent "Processes" page (prototype `fluent/Processes.tsx`).

use std::fmt::Write as _;

use crate::painter::{Rect, TextAlign, UiGlyph};
use crate::themes::shared::kit::{self, BASE, BASE_SEMI, Icon, KPI, SMALL, TITLE, tr};
use crate::themes::shared::tokens::RADIUS_XL;
use crate::{
    ContextTarget, DoubleClickAction, DoubleClickRegion, RClickRegion, UiAction, VeltUi,
    format_mem_unit_into, format_rate_unit_into,
};
use velt_state::{AppState, ProcessFilter, ProcessListItem, ProcessRow, SortColumn, ViewMode};

const HEADER_H: f32 = 60.0;
const GROUP_H: f32 = 40.0;

fn sort_metric(sort: SortColumn) -> SortColumn {
    match sort {
        SortColumn::Cpu
        | SortColumn::Memory
        | SortColumn::Disk
        | SortColumn::Net
        | SortColumn::Gpu
        | SortColumn::Threads => sort,
        _ => SortColumn::Memory,
    }
}

fn format_cell_unit<'a>(
    ui: &VeltUi,
    row: &ProcessRow,
    col: SortColumn,
    buf: &'a mut String,
) -> &'a str {
    match col {
        SortColumn::Cpu => {
            buf.clear();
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
            buf.clear();
            let _ = write!(buf, "{} / {}", row.threads, row.handles);
            buf.as_str()
        }
        _ => "—",
    }
}

fn metric_value(row: &ProcessRow, col: SortColumn) -> f32 {
    match col {
        SortColumn::Cpu => row.cpu_percent,
        SortColumn::Gpu => row.gpu_percent,
        SortColumn::Memory => row.memory_bytes as f32,
        SortColumn::Disk => row.disk_bytes_per_sec as f32,
        SortColumn::Net => row.net_bps as f32,
        _ => 0.0,
    }
}

fn heat_load(col: SortColumn, value: f32, total_mem: f32) -> f32 {
    let raw = match col {
        SortColumn::Cpu | SortColumn::Gpu => value / 100.0,
        SortColumn::Memory => value / total_mem.max(1.0),
        SortColumn::Disk => value / (20.0 * 1024.0 * 1024.0),
        SortColumn::Net => value / (4.0 * 1024.0 * 1024.0),
        _ => 0.0,
    };
    raw.clamp(0.0, 1.0)
}

fn sort_label(col: SortColumn) -> &'static str {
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

fn draw_sort_label(
    ui: &VeltUi,
    column: Rect,
    label: &str,
    align: TextAlign,
    y: f32,
    arrow_angle: Option<f32>,
) {
    let t = ui.theme;
    let (left, right) = (column.x + 12.0, column.x + column.w - 12.0);
    let y = column.y + y;
    let suffix = if arrow_angle.is_some() { 16.0 } else { 0.0 };
    let w = ui
        .painter
        .measure_text_width(label, SMALL)
        .ceil()
        .min((right - left - suffix).max(0.0));
    let x = if matches!(align, TextAlign::Right) {
        right - w - suffix
    } else {
        left
    };
    let label_r = Rect::new(x, y, w + 1.0, 18.0);
    let ink = if arrow_angle.is_some() {
        t.text_1
    } else {
        t.text_2
    };
    kit::draw_ellipsis(ui, label, label_r, SMALL, TextAlign::Left, &ink);
    if let Some(angle) = arrow_angle {
        let cx = (x + w + 10.0).round();
        let cy = y + 9.0;
        let (sin, cos) = angle.sin_cos();
        let turn = |dx: f32, dy: f32| (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
        let (ax, ay) = turn(-4.0, -2.0);
        let (bx, by) = turn(0.0, 2.0);
        let (dx, dy) = turn(4.0, -2.0);
        ui.painter.draw_line(ax, ay, bx, by, 1.55, &ink);
        ui.painter.draw_line(bx, by, dx, dy, 1.55, &ink);
    }
}

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect, items: &[ProcessListItem]) {
    let full_area = area;
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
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
    let active_metric = sort_metric(state.sort);
    let now = ui.animation_time();
    let angle = ui
        .fluent
        .sort_chevron_angle(state.sort, state.sort_asc, now, ui.motion_enabled);
    let pro = state.mode == ViewMode::Pro;
    let show_drawer = ui.drawer_open && state.selected_process.is_some();

    // Selected process details for header commands.
    let selected = state.selected_process.and_then(|key| {
        items
            .iter()
            .find(|i| i.focus_key(state.mode) == Some(key))
            .map(|i| (key.0, key.1, i.row.is_efficiency_mode))
    });
    let filtered = state.filter != ProcessFilter::All
        || !state.search_query.trim().is_empty()
        || state.leak_filter_only;

    // ── Header command bar ──────────────────────────────────────────────
    let title = tr("进程", "Processes");
    let run_l = tr("运行新任务", "Run new task");
    let end_l = tr("结束任务", "End task");
    let eco_l = tr("效率模式", "Efficiency mode");
    let det_l = tr("详细信息", "Details");
    let run_w = kit::button_width(ui, run_l, Some(Icon::Plus), false);
    let end_w = kit::button_width(ui, end_l, Some(Icon::Glyph(UiGlyph::Stop)), false);
    let eco_w = kit::button_width(ui, eco_l, Some(Icon::Glyph(UiGlyph::Leaf)), false);
    let det_w = kit::button_width(ui, det_l, Some(Icon::Glyph(UiGlyph::Eye)), false);
    let pause_w = 32.0;
    let more_w = 32.0;
    let total_w = run_w + end_w + eco_w + det_w + pause_w + more_w + 22.0;
    let tools_y = kit::page_header(ui, area, title, None, 32.0);
    let title_w = ui.painter.measure_text_width(title, TITLE);
    let (by, content_y) = if title_w + 64.0 + total_w > area.w {
        (tools_y - 8.0, tools_y + 32.0)
    } else {
        (area.y + 16.0, tools_y)
    };
    let mut btn_x = area.x + area.w - 24.0 - total_w;
    let run_r = Rect::new(btn_x, by, run_w, 32.0);
    btn_x += run_w + 9.0;
    let end_r = Rect::new(btn_x, by, end_w, 32.0);
    btn_x += end_w;
    let eco_r = Rect::new(btn_x, by, eco_w, 32.0);
    btn_x += eco_w;
    let det_r = Rect::new(btn_x, by, det_w, 32.0);
    btn_x += det_w + 9.0;
    let pause_r = Rect::new(btn_x, by, pause_w, 32.0);
    btn_x += pause_w + 4.0;
    let more_r = Rect::new(btn_x, by, more_w, 32.0);
    ui.col_menu_anchor = more_r;

    kit::button(
        ui,
        run_r,
        run_l,
        Some(Icon::Plus),
        kit::ButtonTone::Subtle,
        false,
        true,
        UiAction::OpenRunModal,
    );
    // End task opens the shared confirmation flow via EndSelected (paper parity).
    kit::button(
        ui,
        end_r,
        end_l,
        Some(Icon::Glyph(UiGlyph::Stop)),
        kit::ButtonTone::Subtle,
        false,
        selected.is_some(),
        UiAction::EndSelected,
    );
    let eco_action = selected.map_or(UiAction::None, |(pid, ct, on)| {
        UiAction::SetEfficiencyModePid(pid, ct, !on)
    });
    let eco_on = selected.is_some_and(|(_, _, on)| on);
    if eco_on {
        ui.painter.fill_rounded_rect(eco_r, 4.0, &t.subtle);
    }
    kit::button(
        ui,
        eco_r,
        eco_l,
        Some(Icon::Glyph(UiGlyph::Leaf)),
        kit::ButtonTone::Subtle,
        false,
        selected.is_some(),
        eco_action,
    );
    if show_drawer {
        ui.painter.fill_rounded_rect(det_r, 4.0, &t.subtle);
    }
    kit::button(
        ui,
        det_r,
        det_l,
        Some(Icon::Glyph(UiGlyph::Eye)),
        kit::ButtonTone::Subtle,
        false,
        state.selected_process.is_some(),
        UiAction::ToggleDrawer,
    );
    // Pause/resume live list updates.
    {
        let hov = kit::hovered(ui, pause_r);
        if state.paused || hov {
            ui.painter.fill_rounded_rect(pause_r, 4.0, &t.subtle);
        }
        kit::draw_icon(
            ui,
            Icon::Glyph(if state.paused {
                UiGlyph::Play
            } else {
                UiGlyph::Pause
            }),
            Rect::new(pause_r.x + 8.0, pause_r.y + 8.0, 16.0, 16.0),
            if state.paused { t.accent } else { t.text_2 },
        );
        ui.push_hit(pause_r, UiAction::TogglePause);
    }
    // View / column menu.
    {
        let hov = kit::hovered(ui, more_r);
        if hov || ui.col_menu_open {
            ui.painter.fill_rounded_rect(more_r, 4.0, &t.subtle);
        }
        kit::draw_icon(
            ui,
            Icon::Dots,
            Rect::new(more_r.x + 8.0, more_r.y + 8.0, 16.0, 16.0),
            if hov { t.text_1 } else { t.text_2 },
        );
        ui.push_hit(more_r, UiAction::ToggleColMenu);
    }

    // ── Filter tabs + search bar ────────────────────────────────────────
    let bar_y = content_y - 2.0;
    let (ready, counts) = ui.process_filter_counts(state);
    let [all, apps, background, system, high] = counts.map(|n| ready.then_some(n as u32));
    let tabs = [
        (tr("全部", "All"), all),
        (tr("应用", "Apps"), apps),
        (tr("后台", "Background"), background),
        ("Windows", system),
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
    let filter_bar = kit::selector_tabs(ui, area.x + 20.0, bar_y, &tabs, sel_filter, |i| {
        UiAction::SetFilter(filters[i])
    });
    let mut content_top = content_y + 40.0;
    // The title search and table filter use the same input. Keep only one
    // layout so click, focus ring and IME caret always refer to the same box.
    if ui.search_rect.w == 0.0 {
        let search_right = area.x + area.w - 24.0;
        let available = search_right - filter_bar.x - filter_bar.w - 12.0;
        let inline = available >= 160.0;
        let search_w = if inline {
            available.min(240.0)
        } else {
            240.0_f32.min(area.w - 48.0)
        };
        let search_r = Rect::new(
            search_right - search_w,
            if inline {
                bar_y + 4.0
            } else {
                bar_y + filter_bar.h + 4.0
            },
            search_w,
            32.0,
        );
        kit::text_box(
            ui,
            search_r,
            state.search_query.as_str(),
            velt_core::i18n::strings()
                .ui_nav
                .search_processes_placeholder,
            crate::FocusedInput::Search,
            UiAction::FocusSearch,
            Some(UiAction::ClearSearch),
        );
        content_top = content_top.max(search_r.y + search_r.h + 6.0);
    }
    let alerts = state.leak_alerts();
    let alert_count = alerts.len();
    let primary_alert = alerts
        .iter()
        .max_by_key(|a| a.kind.severity())
        .map(|a| (a.key, a.kind));
    let banner_h = if primary_alert.is_some() { 36.0 } else { 0.0 };
    if let Some((primary_key, primary_kind)) = primary_alert {
        let sp = &velt_core::i18n::strings().ui_processes;
        let br = Rect::new(area.x + 24.0, content_top, (area.w - 48.0).max(80.0), 32.0);
        ui.painter
            .fill_rounded_rect(br, 4.0, &kit::alpha(t.amber, 0.12));
        ui.painter
            .stroke_rounded_rect(br, 4.0, 1.0, &kit::alpha(t.amber, 0.35));
        kit::draw_icon(
            ui,
            Icon::Glyph(UiGlyph::Warning),
            Rect::new(br.x + 10.0, br.y + 9.0, 14.0, 14.0),
            t.amber,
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
    }
    let inner = Rect::new(
        area.x + 24.0,
        content_top + banner_h,
        (area.w - 48.0).max(80.0),
        (area.y + area.h - 16.0 - content_top - banner_h).max(60.0),
    );

    let side = inner.w >= 840.0 && inner.h >= 330.0;
    let drawer_w = 356.0_f32.min((inner.w * 0.42).max(320.0));
    let list_w = if show_drawer && side {
        (inner.w - drawer_w - 12.0).max(260.0)
    } else {
        inner.w
    };

    // Optional frozen info bar.
    let list_top = inner.y;
    let list_area = Rect::new(inner.x, list_top, list_w, inner.h);

    // ── Process list card ───────────────────────────────────────────────
    let card_r = Rect::new(list_area.x, list_area.y, list_area.w, list_area.h);
    kit::card_fill(ui, card_r, RADIUS_XL);

    // Column model (respects the shared column-visibility settings).
    let split = show_drawer && side;
    let tight = split && list_w < 900.0;
    let col_w = if tight { 100.0 } else { 112.0 };
    let identity_w = if pro && list_w >= 980.0 { 176.0 } else { 0.0 };
    let status_w = if ui.show_col_status && list_w >= 900.0 {
        100.0
    } else {
        0.0
    };
    let extra_w = identity_w + status_w;
    let mut cols: [SortColumn; 6] = [SortColumn::Cpu; 6];
    let mut n_cols = 0;
    for (col, enabled) in [
        (SortColumn::Cpu, true),
        (SortColumn::Memory, true),
        (SortColumn::Disk, ui.show_col_disk),
        (SortColumn::Gpu, ui.show_col_gpu),
        (SortColumn::Net, ui.show_col_net),
        (SortColumn::Threads, ui.show_col_threads),
    ] {
        if enabled || col == active_metric {
            cols[n_cols] = col;
            n_cols += 1;
        }
    }
    let threads_w = (ui
        .painter
        .measure_text_width(sort_label(SortColumn::Threads), SMALL)
        + 44.0)
        .ceil()
        .max(134.0);
    let width_of = |col| {
        if col == SortColumn::Threads {
            threads_w
        } else {
            col_w
        }
    };
    let min_name = if split { 220.0 } else { 154.0 };
    let metrics_w = kit::fit_process_columns(
        &mut cols,
        &mut n_cols,
        active_metric,
        list_w - extra_w - 12.0 - min_name,
        col_w,
        threads_w,
    );
    let metrics_right = card_r.x + card_r.w;
    let metrics_x = metrics_right - metrics_w;
    let extra_x = metrics_x - extra_w;
    let name_x = card_r.x + 8.0;
    let name_w = (extra_x - name_x - 4.0).max(90.0);

    // Sticky header.
    let head_r = Rect::new(card_r.x, card_r.y, card_r.w, HEADER_H);
    ui.painter.fill_rect(head_r, &t.card);
    ui.painter.draw_line(
        head_r.x + 1.0,
        head_r.y + HEADER_H - 0.5,
        head_r.x + head_r.w - 1.0,
        head_r.y + HEADER_H - 0.5,
        1.0,
        &t.border,
    );
    let name_head = Rect::new(head_r.x, head_r.y, name_w + 8.0, HEADER_H);
    draw_sort_label(
        ui,
        name_head,
        tr("名称", "Name"),
        TextAlign::Left,
        34.0,
        (state.sort == SortColumn::Name).then_some(angle),
    );
    ui.push_hit(name_head, UiAction::SortBy(SortColumn::Name));
    let latest = state.latest.as_ref().map(|s| &s.summary);
    let total_mem = latest
        .map(|s| s.memory_total_bytes.max(1) as f32)
        .unwrap_or(1.0);
    let mut fmt_buf = std::mem::take(&mut ui.fmt_buf);
    for (c, &col) in cols.iter().enumerate().take(n_cols) {
        let cx = metrics_x + c as f32 * col_w;
        let cr = Rect::new(cx, head_r.y, width_of(col), HEADER_H);
        let on = col == state.sort;
        let hov = kit::hovered(ui, cr);
        if on || hov {
            ui.painter.fill_rect(cr, &t.subtle);
        }
        ui.painter
            .draw_line(cr.x, cr.y + 1.0, cr.x, cr.y + cr.h - 1.0, 1.0, &t.border);
        // Big total value.
        fmt_buf.clear();
        let total_s: &str = match col {
            SortColumn::Threads => {
                if let Some(s) = latest {
                    let _ = write!(fmt_buf, "{} / {}", s.thread_count, s.handle_count);
                    fmt_buf.as_str()
                } else {
                    "—"
                }
            }
            SortColumn::Cpu => {
                if let Some(v) = latest.and_then(|s| s.cpu_rate()) {
                    let _ = write!(fmt_buf, "{v:.1}%");
                    fmt_buf.as_str()
                } else {
                    "—"
                }
            }
            SortColumn::Memory => {
                if let Some(s) = latest {
                    format_mem_unit_into(&mut fmt_buf, s.memory_used_bytes, ui.byte_unit)
                } else {
                    "—"
                }
            }
            SortColumn::Disk => {
                if let Some(s) = latest.filter(|s| {
                    s.disk_throughput_available
                        && s.process_io_source == velt_core::ProcessIoSource::PhysicalDisk
                }) {
                    format_rate_unit_into(&mut fmt_buf, s.disk_total_bytes_per_sec, ui.byte_unit)
                } else {
                    "—"
                }
            }
            SortColumn::Net => {
                if let Some((rx, tx)) = latest
                    .filter(|s| s.process_net_source == velt_core::ProcessNetSource::Etw)
                    .and_then(|s| s.network_rates())
                {
                    format_rate_unit_into(&mut fmt_buf, rx.saturating_add(tx), ui.byte_unit)
                } else {
                    "—"
                }
            }
            SortColumn::Gpu => {
                if let Some(v) = latest.and_then(|s| s.widget_gpu_rate()) {
                    let _ = write!(fmt_buf, "{v:.0}%");
                    fmt_buf.as_str()
                } else {
                    "—"
                }
            }
            _ => "—",
        };
        let total_w = cr.w - 16.0;
        let total_style = if ui.painter.measure_text_width(total_s, KPI) <= total_w {
            KPI
        } else if ui.painter.measure_text_width(total_s, BASE_SEMI) <= total_w {
            BASE_SEMI
        } else {
            SMALL
        };
        ui.painter.draw_text(
            total_s,
            Rect::new(cr.x + 4.0, cr.y + 16.0, total_w, 22.0),
            total_style,
            TextAlign::Right,
            &t.text_1,
        );
        draw_sort_label(
            ui,
            cr,
            if col == SortColumn::Net {
                latest
                    .map_or(Default::default(), |s| s.process_net_source)
                    .label()
            } else if col == SortColumn::Disk {
                latest
                    .map_or(Default::default(), |s| s.process_io_source)
                    .label()
            } else {
                sort_label(col)
            },
            TextAlign::Right,
            37.0,
            on.then_some(angle),
        );
        ui.push_hit(cr, UiAction::SortBy(col));
    }
    if identity_w > 0.0 {
        let pid_r = Rect::new(extra_x, head_r.y, 72.0, HEADER_H);
        let user_r = Rect::new(extra_x + 72.0, head_r.y, 104.0, HEADER_H);
        draw_sort_label(
            ui,
            pid_r,
            "PID",
            TextAlign::Right,
            34.0,
            (state.sort == SortColumn::Pid).then_some(angle),
        );
        draw_sort_label(
            ui,
            user_r,
            tr("用户", "User"),
            TextAlign::Left,
            34.0,
            (state.sort == SortColumn::User).then_some(angle),
        );
        ui.push_hit(pid_r, UiAction::SortBy(SortColumn::Pid));
        ui.push_hit(user_r, UiAction::SortBy(SortColumn::User));
    }
    let status_x = extra_x + identity_w;
    if status_w > 0.0 {
        let status_r = Rect::new(status_x, head_r.y, status_w, HEADER_H);
        draw_sort_label(
            ui,
            status_r,
            tr("状态", "Status"),
            TextAlign::Left,
            34.0,
            (state.sort == SortColumn::Status).then_some(angle),
        );
        ui.push_hit(status_r, UiAction::SortBy(SortColumn::Status));
    }
    // Header context menu (columns & view actions), matching the Paper theme.
    {
        let title_start = ui.context_titles.len();
        ui.context_titles
            .push_str(velt_core::i18n::strings().ui_processes.ctx_title_columns);
        let title_end = ui.context_titles.len();
        ui.rclick_regions.push(RClickRegion {
            rect: head_r,
            title: title_start..title_end,
            target: ContextTarget::ProcessHeader,
        });
    }

    // Virtualized rows below the sticky header.
    let viewport = Rect::new(
        card_r.x,
        card_r.y + HEADER_H,
        card_r.w,
        (card_r.h - HEADER_H).max(1.0),
    );
    let row_h = match ui.row_density {
        0 => 30.0,
        2 => 44.0,
        _ => 36.0,
    };
    let mut total_h = 0.0_f32;
    for it in items {
        total_h += if it.category_header.is_some() {
            GROUP_H
        } else {
            row_h
        };
    }
    let branch = ui.process_disclosure_layout(items, row_h, state);
    let disclosure = branch.and(ui.proc_expand_anim.take());
    let extent = disclosure.as_ref().map_or(0.0, |d| d.layout_extent(branch));
    let scroll = kit::begin_scroll(ui, viewport, total_h + extent);
    ui.start_process_table_frame(viewport, scroll, branch.is_some());
    let row_hit_start = ui.hit_regions.len();
    let row_dbl_start = ui.dbl_regions.len();
    let row_rclick_start = ui.rclick_regions.len();
    let _clip = ui.painter.push_clip(viewport);

    let selected_key = state.selected_process;
    let mut y = viewport.y - scroll;
    let mut branch_frame = crate::table_disclosure::BranchFrame::new(branch, viewport);
    let row_iter = crate::table_disclosure::process_paint_rows(items, disclosure.as_ref(), branch);
    for (index, it) in row_iter.enumerate() {
        let h = if it.category_header.is_some() {
            GROUP_H
        } else {
            row_h
        };
        let frame = branch_frame.row(index, y, h);
        y += h;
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
            // A moving row is a card surface, not glyphs sliding over other glyphs.
            let mut bg = kit::mix(t.surface, t.card, t.card.a);
            bg.a = 1.0;
            ui.painter
                .fill_rect(Rect::new(card_r.x + 1.0, ry, card_r.w - 2.0, h), &bg);
        }
        if let Some(header) = it.category_header {
            let rr = Rect::new(card_r.x, ry, card_r.w, GROUP_H);
            if kit::hovered(ui, rr) {
                ui.painter.fill_rect(rr, &t.subtle);
            }
            crate::components::widgets::draw_chevron_t(
                &ui.painter,
                Rect::new(rr.x + 14.0, rr.y + 12.0, 14.0, 14.0),
                frame.chevron.unwrap_or(f32::from(!header.collapsed)),
                t.text_2,
            );
            let mut b = kit::StackFmt::<48>::new();
            let _ = write!(b, "{} ({})", header.category.label(), header.count);
            ui.painter.draw_text(
                b.as_str(),
                Rect::new(rr.x + 34.0, rr.y, rr.w - 48.0, GROUP_H),
                BASE_SEMI,
                TextAlign::Left,
                &t.text_1,
            );
            ui.push_hit(rr, UiAction::ToggleCategory(header.category));
            continue;
        }
        let row = &it.row;
        let rr = Rect::new(card_r.x, ry, card_r.w, row_h);
        let identity = it.focus_key(state.mode);
        let is_selected = identity.is_some() && selected_key == identity;
        let hov = kit::hovered(ui, rr);
        if is_selected {
            ui.painter.fill_rect(rr, &t.accent_soft);
            ui.painter.fill_rounded_rect(
                Rect::new(rr.x + 2.0, rr.y + rr.h * 0.25, 3.0, rr.h * 0.5),
                2.0,
                &t.accent,
            );
        } else if hov {
            ui.painter.fill_rect(rr, &t.subtle);
        }
        // Name cell.
        let indent = if it.is_group_child { 32.0 } else { 0.0 };
        let mut nx = rr.x + 8.0 + indent;
        let chev_r = Rect::new(nx, rr.y, 24.0, rr.h);
        if it.has_children {
            let chov = kit::hovered(ui, chev_r);
            if chov {
                ui.painter.fill_rounded_rect(
                    Rect::new(chev_r.x + 2.0, chev_r.y + (row_h - 22.0) * 0.5, 22.0, 22.0),
                    4.0,
                    &t.subtle,
                );
            }
            crate::components::widgets::draw_chevron_t(
                &ui.painter,
                Rect::new(chev_r.x + 6.0, rr.y + (row_h - 14.0) * 0.5, 14.0, 14.0),
                frame.chevron.unwrap_or(f32::from(it.is_expanded)),
                if chov { t.text_1 } else { t.text_2 },
            );
            ui.push_hit(chev_r, UiAction::ToggleExpandPid(row.pid));
        }
        nx += 24.0;
        // Show each process's own icon, including expanded child processes.
        let icon_sz = 16.0;
        ui.draw_process_icon(
            row.icon_exe_path(),
            Rect::new(
                nx,
                (rr.y + (row_h - icon_sz) * 0.5).round(),
                icon_sz,
                icon_sz,
            ),
        );
        nx += 22.0;
        #[cfg(feature = "plus")]
        let ppl_badge = ui
            .process_protection(row.pid, row.create_time)
            .and_then(|prot| crate::plus::pages::protection_badge(&prot));
        #[cfg(feature = "plus")]
        let ppl_w = ppl_badge.map_or(0.0, |badge| {
            crate::plus::pages::protection_badge_width(ui, badge, SMALL)
        });
        #[cfg(feature = "plus")]
        let base_name_avail = (extra_x - nx - 4.0).max(40.0);
        #[cfg(feature = "plus")]
        let name_avail = (base_name_avail
            - if ppl_badge.is_some() {
                ppl_w + 6.0
            } else {
                0.0
            })
        .max(24.0);
        #[cfg(not(feature = "plus"))]
        let name_avail = (extra_x - nx - 4.0).max(40.0);
        let display_name = if it.has_children && !pro {
            row.group_display_name()
        } else if pro {
            row.name.as_str()
        } else if let Some(role) = row.subprocess_role {
            role.label()
        } else {
            row.name.as_str()
        };
        let mut name_buf = kit::StackFmt::<96>::new();
        if it.has_children && !it.is_group_child {
            let _ = write!(name_buf, "{} ({})", display_name, row.child_count);
        } else {
            let _ = write!(name_buf, "{display_name}");
        }
        let name_col = if row.is_suspended {
            kit::alpha(t.text_1, 0.6)
        } else {
            t.text_1
        };
        kit::draw_ellipsis(
            ui,
            name_buf.as_str(),
            Rect::new(nx, rr.y, name_avail, row_h),
            BASE,
            TextAlign::Left,
            &name_col,
        );
        #[cfg(feature = "plus")]
        if let Some(badge) = ppl_badge {
            let drawn_w = ui
                .painter
                .measure_text_width(name_buf.as_str(), BASE)
                .min(name_avail);
            let badge_x = nx + drawn_w + 6.0;
            if badge_x + ppl_w <= extra_x - 4.0 {
                crate::plus::pages::draw_protection_badge(
                    ui,
                    Rect::new(badge_x, rr.y + (row_h - 16.0) * 0.5, ppl_w, 16.0),
                    badge,
                    SMALL,
                );
            }
        }
        if pro && it.is_group_child {
            // Sub-role label after the exe name.
            let nw = ui.painter.measure_text_width(row.name.as_str(), BASE);
            if nw + 12.0 < name_avail {
                kit::draw_ellipsis(
                    ui,
                    row.subprocess_role.map_or("", |r| r.label()),
                    Rect::new(nx + nw + 8.0, rr.y, name_avail - nw - 8.0, row_h),
                    SMALL,
                    TextAlign::Left,
                    &t.text_3,
                );
            }
        }
        if identity_w > 0.0 {
            let mut pb = kit::StackFmt::<16>::new();
            let _ = write!(pb, "{}", row.pid);
            ui.painter.draw_text(
                pb.as_str(),
                Rect::new(extra_x, rr.y, 64.0, row_h),
                SMALL,
                TextAlign::Right,
                &t.text_2,
            );
            kit::draw_ellipsis(
                ui,
                &row.user,
                Rect::new(extra_x + 80.0, rr.y, 96.0, row_h),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
        }
        if status_w > 0.0 {
            let status = row
                .status_label()
                .unwrap_or(velt_core::i18n::strings().common.running);
            let ink = if row.is_hung {
                t.danger
            } else if row.is_efficiency_mode && !row.is_suspended {
                t.ok
            } else {
                t.text_2
            };
            kit::draw_ellipsis(
                ui,
                status,
                Rect::new(status_x + 12.0, rr.y, status_w - 16.0, row_h),
                SMALL,
                TextAlign::Left,
                &ink,
            );
        }
        // Heat metric cells.
        for (c, &col) in cols.iter().enumerate().take(n_cols) {
            let cx = metrics_x + c as f32 * col_w;
            let cr = Rect::new(cx, rr.y, width_of(col), row_h);
            let v = metric_value(row, col);
            let load = heat_load(col, v, total_mem);
            let load = if let Some(metric) = crate::process_motion::metric_index(col) {
                ui.process_motion.heat(it, metric, load)
            } else {
                load
            };
            if load > 0.002 {
                ui.painter
                    .fill_rect(cr, &kit::alpha(t.accent, 0.04 + load * 0.34));
            }
            ui.painter
                .draw_line(cr.x, cr.y, cr.x, cr.y + cr.h, 1.0, &t.border);
            let txt = format_cell_unit(ui, row, col, &mut fmt_buf);
            ui.painter.draw_text(
                txt,
                Rect::new(cr.x + 4.0, cr.y, cr.w - 16.0, cr.h),
                SMALL,
                TextAlign::Right,
                &t.text_1,
            );
        }
        // Hit regions.
        if let Some(key) = identity {
            ui.push_hit(rr, UiAction::SelectProcess(key.0, key.1));
            let title_start = ui.context_titles.len();
            let _ = write!(ui.context_titles, "{} · PID {}", row.name, row.pid);
            let title_end = ui.context_titles.len();
            ui.dbl_regions.push(DoubleClickRegion {
                rect: rr,
                action: if it.has_children {
                    if pro && state.tree_view {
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
            ui.push_hit(rr, UiAction::ToggleExpandPid(row.pid));
        }
        // Keep the expand chevron clickable above the row-wide select hit.
        if it.has_children {
            ui.push_hit(chev_r, UiAction::ToggleExpandPid(row.pid));
        }
        if let Some(checkpoint) = checkpoint {
            ui.discard_table_hits(checkpoint);
        }
    }

    ui.proc_expand_anim = disclosure;
    ui.process_motion.end();
    if items.is_empty() {
        ui.painter.draw_text(
            tr("没有匹配的进程", "No matching processes"),
            Rect::new(card_r.x, viewport.y + 64.0, card_r.w, 24.0),
            BASE,
            TextAlign::Center,
            &t.text_2,
        );
        if filtered {
            let w = kit::button_width(ui, tr("清除筛选", "Clear filters"), None, false);
            let br = Rect::new(card_r.x + (card_r.w - w) * 0.5, viewport.y + 100.0, w, 32.0);
            kit::button(
                ui,
                br,
                tr("清除筛选", "Clear filters"),
                None,
                kit::ButtonTone::Standard,
                false,
                true,
                UiAction::NeutralClearFilters,
            );
        }
    }
    drop(_clip);
    ui.clip_regions_since(row_hit_start, row_dbl_start, row_rclick_start, viewport);

    // ── Details inspector (reuses the shared process drawer) ────────────
    // The shared drawer also borrows this scratch buffer.
    ui.fmt_buf = fmt_buf;
    if show_drawer {
        if side {
            let drawer_rect = Rect::new(
                inner.x + list_w + 12.0,
                inner.y,
                (inner.w - list_w - 12.0).max(240.0),
                inner.h,
            );
            kit::card_fill(ui, drawer_rect, RADIUS_XL);
            let inner_drawer = Rect::new(
                drawer_rect.x + 1.0,
                drawer_rect.y + 1.0,
                (drawer_rect.w - 2.0).max(1.0),
                (drawer_rect.h - 2.0).max(1.0),
            );
            let _dclip = ui.painter.push_clip(inner_drawer);
            ui.draw_pro_drawer(inner_drawer, state, items);
        } else {
            // Narrow-window overlay drawer flush to the right edge of the page
            // with a click-to-dismiss scrim so it never slices the table awkwardly.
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

            let dw = 368.0_f32.min((area.w * 0.82).max(280.0)).min(area.w);
            let drawer_rect = Rect::new(area.x + area.w - dw, area.y, dw, area.h.max(80.0));
            ui.painter.draw_shadow_rounded_rect(drawer_rect, 0.0, 0.55);
            ui.push_hit(drawer_rect, UiAction::None);
            let _dclip = ui.painter.push_clip(drawer_rect);
            ui.draw_pro_drawer(drawer_rect, state, items);
            ui.painter.draw_line(
                drawer_rect.x + 0.5,
                drawer_rect.y,
                drawer_rect.x + 0.5,
                drawer_rect.y + drawer_rect.h,
                1.0,
                &t.border,
            );
        }
    }
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, full_area);
}
