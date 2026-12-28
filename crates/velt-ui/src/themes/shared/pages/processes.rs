//! Fluent "Processes" page (prototype `fluent/Processes.tsx`).

use std::fmt::Write as _;

use crate::painter::{Rect, TextAlign, UiGlyph};
use crate::themes::shared::kit::{self, BASE, BASE_MED, BASE_SEMI, Icon, KPI, SMALL, tr};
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
        SortColumn::Gpu => {
            buf.clear();
            let _ = write!(buf, "{:.1}%", row.gpu_percent);
            buf.as_str()
        }
        SortColumn::Memory => format_mem_unit_into(buf, row.memory_bytes, ui.byte_unit),
        SortColumn::Disk => format_rate_unit_into(buf, row.disk_bytes_per_sec, ui.byte_unit),
        SortColumn::Net => format_rate_unit_into(buf, row.net_bps, ui.byte_unit),
        SortColumn::Threads => {
            buf.clear();
            let _ = write!(buf, "{}", row.threads);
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
        SortColumn::Threads => tr("线程", "Threads"),
        _ => "",
    }
}

pub(crate) fn draw(ui: &mut VeltUi, state: &AppState, area: Rect, items: &[ProcessListItem]) {
    let hit_start = ui.hit_regions.len();
    let dbl_start = ui.dbl_regions.len();
    let rclick_start = ui.rclick_regions.len();
    let t = ui.theme;
    let active_metric = sort_metric(state.sort);
    let pro = state.mode == ViewMode::Pro;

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
    let mut btn_x: f32;
    let by = area.y + 16.0;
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
    // Right-aligned cluster.
    let total_w = run_w + 9.0 + end_w + eco_w + det_w + 9.0 + pause_w + 4.0 + more_w + 8.0;
    btn_x = (area.x + area.w - 24.0 - total_w).max(area.x + 220.0);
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

    let content_y = kit::page_header(ui, area, tr("进程", "Processes"), None, 32.0);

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
    if pro || kit::hovered(ui, det_r) {
        ui.painter.fill_rounded_rect(det_r, 4.0, &t.subtle);
    }
    kit::button(
        ui,
        det_r,
        det_l,
        Some(Icon::Glyph(UiGlyph::Eye)),
        kit::ButtonTone::Subtle,
        false,
        true,
        if pro {
            UiAction::SetMode(ViewMode::Normal)
        } else {
            UiAction::SetMode(ViewMode::Pro)
        },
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
    let count_filter = |f: ProcessFilter| -> u32 {
        items
            .iter()
            .filter(|i| {
                i.category_header.is_none()
                    && !i.is_group_child
                    && match f {
                        ProcessFilter::All => true,
                        ProcessFilter::App => i.row.group == velt_core::ProcessGroup::App,
                        ProcessFilter::Background => {
                            i.row.group == velt_core::ProcessGroup::Background
                        }
                        ProcessFilter::System => {
                            i.row.category == velt_core::ProcessCategory::Windows
                                || i.row.group == velt_core::ProcessGroup::System
                        }
                        ProcessFilter::HighUsage => {
                            i.row.cpu_percent >= 3.0 || i.row.memory_bytes >= 512 * 1024 * 1024
                        }
                    }
            })
            .count() as u32
    };
    let all_n = items
        .iter()
        .filter(|i| i.category_header.is_none() && !i.is_group_child)
        .count() as u32;
    let app_n = count_filter(ProcessFilter::App);
    let bg_n = count_filter(ProcessFilter::Background);
    let sys_n = count_filter(ProcessFilter::System);
    let high_n = count_filter(ProcessFilter::HighUsage);
    let tabs: [(&str, Option<u32>); 5] = [
        (tr("全部", "All"), Some(all_n)),
        (tr("应用", "Apps"), Some(app_n)),
        (tr("后台", "Background"), Some(bg_n)),
        ("Windows", Some(sys_n)),
        (tr("高占用", "High usage"), Some(high_n)),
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
    kit::selector_tabs(ui, area.x + 20.0, bar_y, &tabs, sel_filter, |i| {
        UiAction::SetFilter(filters[i])
    });
    let search_w = 240.0_f32.min((area.w * 0.34).max(130.0));
    let search_r = Rect::new(
        area.x + area.w - 24.0 - search_w,
        bar_y + 4.0,
        search_w,
        32.0,
    );
    kit::text_box(
        ui,
        search_r,
        state.search_query.as_str(),
        tr("按名称或 PID 筛选", "Filter by name or PID"),
        crate::FocusedInput::Search,
        UiAction::FocusSearch,
        Some(UiAction::ClearSearch),
    );

    let content_top = content_y + 40.0;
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

    let show_drawer = ui.drawer_open && state.selected_process.is_some();
    let side = inner.w >= 960.0;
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
    let mut cols: [SortColumn; 6] = [SortColumn::Cpu; 6];
    let n_cols: usize = if list_w < 560.0 {
        cols[0] = active_metric;
        1
    } else {
        cols[0] = SortColumn::Cpu;
        cols[1] = SortColumn::Memory;
        let mut n = 2usize;
        if list_w >= 820.0 {
            for (col, show) in [
                (SortColumn::Gpu, ui.show_col_gpu),
                (SortColumn::Disk, ui.show_col_disk),
                (SortColumn::Net, ui.show_col_net),
                (SortColumn::Threads, ui.show_col_threads),
            ] {
                if show && !cols[..n].contains(&col) && n < cols.len() {
                    cols[n] = col;
                    n += 1;
                }
            }
        }
        if !cols[..n].contains(&active_metric) && n < cols.len() {
            cols[n] = active_metric;
            n += 1;
        }
        n
    };
    let tight = show_drawer && side && list_w < 900.0;
    let col_w = if tight { 100.0 } else { 112.0 };
    let show_status_col = !pro && ui.show_col_status;
    let extra_w = if pro && list_w >= 980.0 && !tight {
        72.0 + 104.0
    } else if show_status_col && list_w >= 900.0 && !tight {
        84.0
    } else {
        0.0
    };
    let metrics_right = card_r.x + card_r.w;
    let metrics_x = metrics_right - n_cols as f32 * col_w;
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
    ui.painter.draw_text(
        tr("名称", "Name"),
        Rect::new(
            head_r.x + 16.0,
            head_r.y + HEADER_H - 26.0,
            name_w - 16.0,
            18.0,
        ),
        SMALL,
        TextAlign::Left,
        &t.text_2,
    );

    let latest = state.latest.as_ref().map(|s| &s.summary);
    let total_mem = latest
        .map(|s| s.memory_total_bytes.max(1) as f32)
        .unwrap_or(1.0);
    let mut fmt_buf = std::mem::take(&mut ui.fmt_buf);
    for (c, &col) in cols.iter().enumerate().take(n_cols) {
        let cx = metrics_x + c as f32 * col_w;
        let cr = Rect::new(cx, head_r.y, col_w, HEADER_H);
        let on = col == active_metric;
        let hov = kit::hovered(ui, cr);
        if on || hov {
            ui.painter.fill_rect(cr, &t.subtle);
        }
        ui.painter
            .draw_line(cr.x, cr.y + 1.0, cr.x, cr.y + cr.h - 1.0, 1.0, &t.border);
        if on {
            kit::draw_icon(
                ui,
                if state.sort_asc {
                    Icon::ChevronUp
                } else {
                    Icon::ChevronDown
                },
                Rect::new((cr.x + cr.w * 0.5 - 6.0).round(), cr.y + 3.0, 12.0, 12.0),
                t.text_2,
            );
        }
        // Big total value.
        fmt_buf.clear();
        let total_s: &str = match col {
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
                if let Some(s) = latest {
                    format_rate_unit_into(&mut fmt_buf, s.disk_total_bytes_per_sec, ui.byte_unit)
                } else {
                    "—"
                }
            }
            SortColumn::Net => {
                if let Some((rx, tx)) = latest.and_then(|s| s.network_rates()) {
                    format_rate_unit_into(&mut fmt_buf, rx.saturating_add(tx), ui.byte_unit)
                } else {
                    "—"
                }
            }
            SortColumn::Gpu => {
                if let Some(s) = latest {
                    let _ = write!(fmt_buf, "{:.0}%", s.gpu_utilization_percent);
                    fmt_buf.as_str()
                } else {
                    "—"
                }
            }
            _ => "—",
        };
        ui.painter.draw_text(
            total_s,
            Rect::new(cr.x + 4.0, cr.y + 16.0, cr.w - 16.0, 22.0),
            KPI,
            TextAlign::Right,
            &t.text_1,
        );
        ui.painter.draw_text(
            sort_label(col),
            Rect::new(cr.x + 4.0, cr.y + 37.0, cr.w - 16.0, 16.0),
            SMALL,
            TextAlign::Right,
            &t.text_2,
        );
        ui.push_hit(cr, UiAction::SortBy(col));
    }
    if extra_w > 0.0 {
        if pro {
            let pid_r = Rect::new(extra_x, head_r.y, 72.0, HEADER_H);
            let user_r = Rect::new(extra_x + 72.0, head_r.y, 104.0, HEADER_H);
            ui.painter.draw_text(
                "PID",
                Rect::new(pid_r.x, pid_r.y + HEADER_H - 26.0, pid_r.w - 8.0, 18.0),
                SMALL,
                TextAlign::Right,
                &t.text_2,
            );
            ui.painter.draw_text(
                tr("用户", "User"),
                Rect::new(
                    user_r.x + 8.0,
                    user_r.y + HEADER_H - 26.0,
                    user_r.w - 12.0,
                    18.0,
                ),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
            ui.push_hit(pid_r, UiAction::SortBy(SortColumn::Pid));
            ui.push_hit(user_r, UiAction::SortBy(SortColumn::User));
        } else {
            ui.painter.draw_text(
                tr("状态", "Status"),
                Rect::new(extra_x, head_r.y + HEADER_H - 26.0, extra_w - 8.0, 18.0),
                SMALL,
                TextAlign::Left,
                &t.text_2,
            );
            ui.push_hit(
                Rect::new(extra_x, head_r.y, extra_w, HEADER_H),
                UiAction::SortBy(SortColumn::Status),
            );
        }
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
    let scroll = kit::begin_scroll(ui, viewport, total_h);
    let _clip = ui.painter.push_clip(viewport);

    let selected_key = state.selected_process;
    let mut y = viewport.y - scroll;
    for it in items {
        let h = if it.category_header.is_some() {
            GROUP_H
        } else {
            row_h
        };
        if y + h < viewport.y - 1.0 {
            y += h;
            continue;
        }
        if y > viewport.y + viewport.h + 1.0 {
            break;
        }
        let ry = y.round();
        if let Some(header) = it.category_header {
            let rr = Rect::new(card_r.x, ry, card_r.w, GROUP_H);
            if kit::hovered(ui, rr) {
                ui.painter.fill_rect(rr, &t.subtle);
            }
            kit::draw_icon(
                ui,
                if header.collapsed {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                },
                Rect::new(rr.x + 14.0, rr.y + 12.0, 14.0, 14.0),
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
            y += h;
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
            kit::draw_icon(
                ui,
                if it.is_expanded {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                Rect::new(chev_r.x + 6.0, rr.y + (row_h - 14.0) * 0.5, 14.0, 14.0),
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
        let display_name = if pro {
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
        // Extra columns (status or PID + user).
        if extra_w > 0.0 {
            if pro {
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
            } else {
                let sx = extra_x + 4.0;
                let sy = rr.y + row_h * 0.5;
                if row.is_efficiency_mode && !it.is_group_child {
                    kit::draw_icon(
                        ui,
                        Icon::Glyph(UiGlyph::Leaf),
                        Rect::new(sx, sy - 7.0, 14.0, 14.0),
                        t.ok,
                    );
                }
                if row.is_suspended && !it.is_group_child {
                    kit::draw_icon(
                        ui,
                        Icon::Glyph(UiGlyph::Pause),
                        Rect::new(sx + 18.0, sy - 7.0, 14.0, 14.0),
                        t.text_2,
                    );
                }
            }
        }
        // Heat metric cells.
        for (c, &col) in cols.iter().enumerate().take(n_cols) {
            let cx = metrics_x + c as f32 * col_w;
            let cr = Rect::new(cx, rr.y, col_w, row_h);
            let v = metric_value(row, col);
            let load = heat_load(col, v, total_mem);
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
        y += h;
    }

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

    // ── Details inspector (reuses the shared process drawer) ────────────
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
    ui.clip_regions_since(hit_start, dbl_start, rclick_start, area);
    ui.fmt_buf = fmt_buf;
    let _ = BASE_MED;
    let _ = Icon::Check;
}
