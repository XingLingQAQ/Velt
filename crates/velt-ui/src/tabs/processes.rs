//! Processes tab: KPI strip, subbar, virtualized process table, and 3-tab inspector drawer.

use std::fmt::Write;

use super::metrics::{Reading, metric_cell};
use crate::components::widgets;
use crate::painter::{FontStyle, Rect, TextAlign, UiGlyph};
use crate::theme::ThemeMode;
use crate::*;
use velt_core::{
    IoPriority, PriorityClass, SignatureStatus, ThreadState, format_filetime_local,
    format_process_uptime, now_unix_secs,
};
use velt_state::{
    AppState, DrawerTab, LifecycleState, ProcessFilter, ProcessListItem, ProcessRow, SortColumn,
    ViewMode,
};

pub(crate) fn anomaly_suggestion(
    alert: &velt_state::Anomaly,
    row: &ProcessRow,
) -> (&'static str, UiAction) {
    use velt_state::AnomalyKind;
    let s = &velt_core::i18n::strings().ui_processes;
    match alert.kind {
        AnomalyKind::Memory | AnomalyKind::RuleMemory => (
            s.action_trim_mem_oneclick,
            UiAction::EmptyWorkingSetPid(row.pid, row.create_time),
        ),
        AnomalyKind::Hung => (s.action_wait_chain, UiAction::AnalyzeWaitChain(alert.key)),
        AnomalyKind::Handles => (
            s.action_threads_handles,
            UiAction::SetDrawerTab(DrawerTab::ThreadsHandles),
        ),
        AnomalyKind::ChildProcesses | AnomalyKind::Cpu => {
            (s.action_view_proc, UiAction::RevealAnomaly(alert.key))
        }
    }
}

fn write_anomaly_value(out: &mut String, kind: velt_state::AnomalyKind, value: u64) {
    if kind.is_memory() {
        write_mem(out, value);
    } else if kind == velt_state::AnomalyKind::Hung {
        let s = &velt_core::i18n::strings().ui_processes;
        out.push_str(if value == 0 {
            s.resp_responding
        } else {
            s.resp_not_responding
        });
    } else {
        let _ = write!(out, "{value}");
        if kind == velt_state::AnomalyKind::Cpu {
            out.push('%');
        }
    }
}

pub(crate) struct ProcessColumnWidths {
    pub(crate) name: f32,
    pub(crate) pid: f32,
    pub(crate) status: f32,
    pub(crate) cpu: f32,
    pub(crate) gpu: f32,
    pub(crate) mem: f32,
    pub(crate) disk: f32,
    pub(crate) net: f32,
    pub(crate) thr: f32,
    pub(crate) port: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct ExtraProcColSpec {
    pub(crate) bit: u32,
    pub(crate) width: f32,
    pub(crate) align: TextAlign,
    pub(crate) mono: bool,
}

impl ExtraProcColSpec {
    pub(crate) fn label(&self) -> &'static str {
        let s = &velt_core::i18n::strings().ui_processes;
        match self.bit {
            velt_core::EXTRA_COL_RUNTIME => s.extra_col_uptime,
            velt_core::EXTRA_COL_KERNEL_USER_CPU => s.extra_col_kernel_user,
            velt_core::EXTRA_COL_CONTEXT_SWITCHES => s.extra_col_ctx_switches,
            velt_core::EXTRA_COL_HARD_FAULTS => s.extra_col_hard_faults,
            velt_core::EXTRA_COL_PAGED_POOL => s.extra_col_paged_pool,
            velt_core::EXTRA_COL_NON_PAGED_POOL => s.extra_col_nonpaged_pool,
            velt_core::EXTRA_COL_GPU_DEDICATED => s.extra_col_vram,
            velt_core::EXTRA_COL_GPU_SHARED => s.extra_col_shared_vram,
            velt_core::EXTRA_COL_COMMAND_LINE => s.extra_col_cmdline,
            velt_core::EXTRA_COL_ARCH => s.extra_col_arch,
            velt_core::EXTRA_COL_ELEVATED => s.extra_col_elevated,
            velt_core::EXTRA_COL_FILE_VERSION => s.extra_col_file_ver,
            velt_core::EXTRA_COL_POWER_USAGE => s.extra_col_power,
            _ => "—",
        }
    }
}

pub(crate) const EXTRA_PROC_COLS: [ExtraProcColSpec; 13] = [
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_RUNTIME,
        width: 78.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_KERNEL_USER_CPU,
        width: 88.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_CONTEXT_SWITCHES,
        width: 88.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_HARD_FAULTS,
        width: 78.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_PAGED_POOL,
        width: 78.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_NON_PAGED_POOL,
        width: 96.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_GPU_DEDICATED,
        width: 96.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_GPU_SHARED,
        width: 88.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_COMMAND_LINE,
        width: 180.0,
        align: TextAlign::Left,
        mono: false,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_ARCH,
        width: 52.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_ELEVATED,
        width: 58.0,
        align: TextAlign::Center,
        mono: false,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_FILE_VERSION,
        width: 86.0,
        align: TextAlign::Center,
        mono: true,
    },
    ExtraProcColSpec {
        bit: velt_core::EXTRA_COL_POWER_USAGE,
        width: 64.0,
        align: TextAlign::Center,
        mono: false,
    },
];

pub(crate) fn extra_cols_total_width(mask: u32) -> f32 {
    EXTRA_PROC_COLS
        .iter()
        .filter(|c| (mask & c.bit) != 0)
        .map(|c| c.width)
        .sum()
}

#[cfg(test)]
impl ProcessColumnWidths {
    pub(crate) fn total(&self) -> f32 {
        self.name
            + self.pid
            + self.status
            + self.cpu
            + self.gpu
            + self.mem
            + self.disk
            + self.net
            + self.thr
            + self.port
    }
}

/// Only samples observed while inspecting this row belong in its sparkline.
#[derive(Default)]
pub(crate) struct InspectorTrend {
    key: Option<(u32, i64, ViewMode, usize)>,
    net_source: velt_core::ProcessNetSource,
    io_source: velt_core::ProcessIoSource,
    last_ms: u64,
    samples: velt_state::RingBuffer<60>,
}

impl InspectorTrend {
    fn set_io_source(&mut self, source: velt_core::ProcessIoSource) {
        if self.io_source != source {
            *self = Self {
                io_source: source,
                ..Self::default()
            };
        }
    }

    fn observe(&mut self, key: (u32, i64, ViewMode, usize), now: u64, value: f32) {
        if self.key != Some(key) || now < self.last_ms || now.saturating_sub(self.last_ms) > 2500 {
            self.key = Some(key);
            self.samples = Default::default();
        } else if self.last_ms == now {
            return;
        }
        self.last_ms = now;
        self.samples.push(value);
    }
}

/// Leave room for rows on short displays without shrinking the hit targets.
fn process_stage_height(height: f32) -> f32 {
    if height < 560.0 { 116.0 } else { 136.0 }
}

fn process_horizon_height(height: f32) -> f32 {
    if height < 560.0 {
        64.0
    } else {
        (height * 0.105).round().clamp(72.0, 104.0)
    }
}

impl VeltUi {
    #[inline(never)]
    pub(crate) fn draw_processes_tab(
        &mut self,
        r: Rect,
        state: &AppState,
        items: &[ProcessListItem],
    ) {
        self.anomaly_hover_text.clear();
        let alerts = state.leak_alerts();
        if alerts.is_empty() {
            self.anomaly_banner_dismissed_count = 0;
        }
        let show_banner = !alerts.is_empty() && alerts.len() != self.anomaly_banner_dismissed_count;
        let banner_h = if show_banner { 36.0 } else { 0.0 };
        if show_banner {
            self.draw_anomaly_banner(Rect::new(r.x, r.y, r.w, banner_h), state);
        }

        let kpi_h = process_stage_height(self.height) + process_horizon_height(self.height);
        let kpi_r = Rect::new(r.x, r.y + banner_h, r.w, kpi_h);
        // On a short screen the fixed inspector controls can consume the entire
        // table height. Fold the charts with the drawer, keeping the live headline.
        let short = r.h - banner_h - kpi_h - SUBBAR_H < 344.0;
        let visible_kpi_h = if short && self.drawer_progress > 0.0 {
            (kpi_h - (kpi_h - 54.0) * self.drawer_progress.clamp(0.0, 1.0)).round()
        } else {
            kpi_h
        };
        if visible_kpi_h < kpi_h {
            let visible = Rect::new(kpi_r.x, kpi_r.y, kpi_r.w, visible_kpi_h);
            let checkpoint = self.table_hit_checkpoint();
            let _clip = self.painter.push_clip(visible);
            self.draw_kpi_strip(visible, state);
            self.clip_regions_since(checkpoint.0, checkpoint.1, checkpoint.2, visible);
        } else {
            self.draw_kpi_strip(kpi_r, state);
        }

        let anim_drawer_w = (self.drawer_width * self.drawer_progress).round();
        let list_w = (r.w - anim_drawer_w).max(200.0);

        let sub_r = Rect::new(r.x, kpi_r.y + visible_kpi_h, r.w, SUBBAR_H);
        self.draw_process_subbar(sub_r, state);

        let work_y = sub_r.y + sub_r.h;
        let work_h = (r.y + r.h - work_y).max(1.0);
        let is_pro = state.mode == ViewMode::Pro;

        let key = (state.view_rev, state.selected_process);
        if self.selected_row_key != Some(key) {
            self.selected_row_index = state.selected_process.and_then(|identity| {
                items
                    .iter()
                    .position(|i| i.focus_key(state.mode) == Some(identity))
            });
            self.selected_row_key = Some(key);
        }
        let selected_idx = self.selected_row_index;
        let dock_target = if selected_idx.is_some() && !self.drawer_open && work_h > 140.0 {
            40.0
        } else {
            0.0
        };
        let dock_h = if dock_target > 0.0 || (!self.drawer_open && self.dock_progress > 0.01) {
            (40.0 * self.dock_progress).round()
        } else {
            0.0
        };
        let list_r = Rect::new(r.x, work_y, list_w, (work_h - dock_h).max(1.0));
        self.draw_process_list(list_r, state, items, is_pro);
        if let Some(idx) = selected_idx
            && dock_h >= 6.0
        {
            let dock_clip = Rect::new(r.x, list_r.y + list_r.h, list_w, dock_h);
            let dock_r = Rect::new(r.x, list_r.y + list_r.h, list_w, 40.0);
            let _clip = self.painter.push_clip(dock_clip);
            self.draw_process_context_dock(dock_r, &items[idx].row);
        }

        if anim_drawer_w >= 8.0 {
            let dw = self.drawer_width.min((r.w - 200.0).max(260.0));
            let drawer_top = work_y;
            let drawer_r = Rect::new(
                r.x + list_w,
                drawer_top,
                dw,
                (r.y + r.h - drawer_top).max(1.0),
            );
            self.drawer_edge_x = Some((drawer_r.x, drawer_r.y, drawer_r.y + drawer_r.h));
            self.draw_pro_drawer(drawer_r, state, items);
        }
        if state.leak_filter_only && !items.iter().any(|i| i.category_header.is_none()) {
            let sp = &velt_core::i18n::strings().ui_processes;
            self.painter.draw_text(
                if state.leak_detector.enabled {
                    sp.anomaly_none_active
                } else {
                    sp.anomaly_disabled
                },
                Rect::new(list_r.x + 12.0, list_r.y + 60.0, list_r.w - 24.0, 28.0),
                FontStyle::Body,
                TextAlign::Center,
                &self.theme.text_2,
            );
        }
        if !self.anomaly_hover_text.is_empty() {
            let w = 360.0f32.min(r.w - 16.0);
            let hint = Rect::new(
                self.hover_pos.0.min(self.width - w - 8.0),
                (self.hover_pos.1 + 24.0).min(self.height - 54.0),
                w,
                44.0,
            );
            self.painter.fill_rounded_rect(hint, 6.0, &self.theme.ink);
            self.painter.draw_text(
                &self.anomaly_hover_text,
                Rect::new(hint.x + 10.0, hint.y, hint.w - 20.0, hint.h),
                FontStyle::Small,
                TextAlign::Left,
                &self.theme.ink_inv,
            );
        }
    }

    #[inline(never)]
    fn draw_anomaly_banner(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        let alerts = state.leak_alerts();
        let Some(primary) = alerts.iter().max_by_key(|a| a.kind.severity()) else {
            return;
        };
        let bg = D2D1_COLOR_F {
            r: t.amber.r,
            g: t.amber.g,
            b: t.amber.b,
            a: if t.mode == ThemeMode::Dark {
                0.14
            } else {
                0.08
            },
        };
        let border = D2D1_COLOR_F {
            r: t.amber.r,
            g: t.amber.g,
            b: t.amber.b,
            a: 0.28,
        };
        self.painter.fill_rect(r, &bg);
        let line_y = (r.y + r.h).round() - 0.5;
        self.painter
            .draw_line(r.x, line_y, r.x + r.w, line_y, 1.0, &border);

        self.painter.draw_ui_glyph(
            UiGlyph::Warning,
            Rect::new(r.x + 14.0, r.y + 11.0, 14.0, 14.0),
            t.amber,
        );

        let close_r = Rect::new(r.x + r.w - 30.0, r.y + 6.0, 22.0, 24.0);
        let primary_row = state.latest.as_ref().and_then(|s| {
            s.processes
                .iter()
                .find(|p| velt_core::ProcessKey::from(*p) == primary.key)
        });
        let sp = &velt_core::i18n::strings().ui_processes;
        let (act_label, act_action) = match (primary.kind, primary_row) {
            (velt_state::AnomalyKind::Memory | velt_state::AnomalyKind::RuleMemory, Some(p)) => (
                sp.btn_trim_mem,
                UiAction::EmptyWorkingSetPid(p.pid, p.create_time),
            ),
            (velt_state::AnomalyKind::Hung, _) => (
                sp.btn_wait_chain_short,
                UiAction::AnalyzeWaitChain(primary.key),
            ),
            _ => (sp.btn_view_details, UiAction::RevealAnomaly(primary.key)),
        };
        let act_w = 82.0;
        let loc_w = 72.0;
        let act_r = Rect::new((close_r.x - 6.0 - act_w).round(), r.y + 6.0, act_w, 24.0);
        let loc_r = Rect::new((act_r.x - 6.0 - loc_w).round(), r.y + 6.0, loc_w, 24.0);

        let proc_name = primary_row.map_or(sp.fallback_proc_name, |p| p.name.as_str());
        self.label_buf.clear();
        let _ = write!(
            self.label_buf,
            "{}{}{}{} {}",
            sp.anomaly_banner_prefix,
            alerts.len(),
            sp.anomaly_banner_mid,
            proc_name,
            primary.kind.label()
        );
        if primary.kind.is_memory() {
            let secs = primary.updated_ms.saturating_sub(primary.since_ms) / 1000;
            let _ = write!(
                self.label_buf,
                "{}{secs}{}",
                sp.anomaly_ws_growth_prefix, sp.anomaly_ws_growth_mid
            );
            write_mem_unit(&mut self.label_buf, primary.baseline_value, self.byte_unit);
            self.label_buf.push_str(sp.anomaly_ws_growth_to);
            write_mem_unit(&mut self.label_buf, primary.current_value, self.byte_unit);
            if primary.current_value > primary.baseline_value {
                self.label_buf.push_str(" (+");
                write_mem_unit(
                    &mut self.label_buf,
                    primary.current_value - primary.baseline_value,
                    self.byte_unit,
                );
                self.label_buf.push(')');
            }
            self.label_buf.push(
                if velt_core::i18n::current_lang() == velt_core::i18n::ResolvedLang::ZhCn {
                    '）'
                } else {
                    ')'
                },
            );
        }
        let text_x = r.x + 34.0;
        let text_w = (loc_r.x - text_x - 10.0).max(40.0);
        self.painter.draw_text(
            &self.label_buf,
            Rect::new(text_x, r.y, text_w, r.h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_1,
        );

        let allow_hover = !self.any_overlay_open() && !self.col_menu_open;
        let loc_hov = allow_hover && loc_r.contains(self.hover_pos.0, self.hover_pos.1);
        widgets::draw_card_frame(
            &self.painter,
            loc_r,
            5.0,
            if loc_hov { t.hover } else { t.surface },
            t.border_strong,
        );
        self.painter.draw_text(
            sp.btn_locate_proc,
            loc_r,
            FontStyle::Small,
            TextAlign::Center,
            &t.text_1,
        );
        self.push_hit(loc_r, UiAction::RevealAnomaly(primary.key));

        self.painter.fill_rounded_rect(act_r, 5.0, &t.ink);
        self.painter.draw_text(
            act_label,
            act_r,
            FontStyle::Small,
            TextAlign::Center,
            &t.ink_inv,
        );
        self.push_hit(act_r, act_action);

        let close_hov = allow_hover && close_r.contains(self.hover_pos.0, self.hover_pos.1);
        if close_hov {
            self.painter.fill_rounded_rect(close_r, 5.0, &t.hover);
        }
        self.painter.draw_text(
            "×",
            close_r,
            FontStyle::Body,
            TextAlign::Center,
            &if close_hov { t.text_1 } else { t.text_2 },
        );
        self.push_hit(close_r, UiAction::DismissAnomalyBanner);
    }

    #[inline(never)]
    pub(crate) fn draw_kpi_strip(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        let i18n = velt_core::i18n::strings();
        let sp = &i18n.ui_processes;
        let sperf = &i18n.ui_performance;
        if self.kpi_key != Some((state.view_rev, self.byte_unit)) {
            let (cpu_v, cpu_s, mem_v, mem_s, dsk_v, dsk_s, net_v) =
                if let Some(snap) = &state.latest {
                    let s = &snap.summary;
                    (
                        s.cpu_rate().map_or_else(
                            || sperf.pending_sample.to_owned(),
                            |cpu| format!("{:.1}%", Fixed::new(cpu)),
                        ),
                        if s.cpu_mhz == 0 {
                            "—".to_owned()
                        } else if s.cpu_mhz_is_live {
                            format!("{:.2} GHz", Fixed::new(s.cpu_mhz as f64 / 1000.0))
                        } else {
                            format!(
                                "{}{:.2} GHz",
                                sperf.base_freq_prefix,
                                Fixed::new(s.cpu_mhz as f64 / 1000.0)
                            )
                        },
                        format_mem_unit(s.memory_used_bytes, self.byte_unit),
                        format!(
                            "/ {}",
                            format_mem_unit(s.memory_total_bytes, self.byte_unit)
                        ),
                        if s.disk_active_available {
                            format!("{:.1}%", Fixed::new(s.disk_active_percent))
                        } else {
                            "—".to_owned()
                        },
                        if s.disk_throughput_available {
                            format_rate_unit(s.disk_total_bytes_per_sec, self.byte_unit)
                        } else {
                            "—".to_owned()
                        },
                        s.network_rates().map_or_else(
                            || "—".to_owned(),
                            |(rx, tx)| format_rate_unit(rx.saturating_add(tx), self.byte_unit),
                        ),
                    )
                } else {
                    (
                        "—".to_owned(),
                        "—".to_owned(),
                        "—".to_owned(),
                        "—".to_owned(),
                        "—".to_owned(),
                        "—".to_owned(),
                        "—".to_owned(),
                    )
                };

            let (gpu_v, gpu_s) = match state.latest.as_ref().map(|snap| &snap.summary) {
                Some(s) if s.telemetry_pending || s.gpu_pending => {
                    (sperf.pending_sample.to_owned(), String::new())
                }
                Some(s) if s.widget_gpu_rate().is_some() => (
                    format!("{:.0}%", Fixed::new(s.gpu_utilization_percent as f64)),
                    s.gpu_name.clone(),
                ),
                _ => ("—".to_owned(), String::new()),
            };
            self.kpi_text = [
                (cpu_v, cpu_s),
                (mem_v, mem_s),
                (dsk_v, dsk_s),
                (
                    net_v,
                    match state
                        .latest
                        .as_ref()
                        .map(|s| s.summary.network_availability())
                    {
                        Some(velt_core::NetworkAvailability::Unavailable) => sperf.sample_failed,
                        Some(velt_core::NetworkAvailability::Disconnected) => sperf.disconnected,
                        Some(velt_core::NetworkAvailability::Ready) => {
                            if state
                                .latest
                                .as_ref()
                                .is_some_and(|s| s.summary.process_net_access_denied)
                            {
                                sp.net_admin_required
                            } else {
                                sp.net_live
                            }
                        }
                        _ => sperf.pending_sample,
                    }
                    .to_owned(),
                ),
                (gpu_v, gpu_s),
            ];

            self.kpi_key = Some((state.view_rev, self.byte_unit));
        }
        let stage_h = process_stage_height(self.height);
        let horizon_h = process_horizon_height(self.height);
        self.painter.fill_vertical_gradient(r, &t.sky_top, &t.sky);
        self.metric_stage_rect = Rect::new(r.x, r.y, r.w, stage_h.min(r.h));

        // 2. Dynamic Editorial Headline ("Top CPU process right now: [Top Process]") + right-aligned ProcessMeta.
        let pad_x = if r.w < 760.0 { 16.0 } else { 32.0 };
        let is_en = velt_core::i18n::is_en();
        // Keep the top hero card synchronized with the active table sort metric
        // (including immediately after switching themes or on initial load).
        if let Some(sort_hero) = match state.sort {
            SortColumn::Cpu => Some(0),
            SortColumn::Memory => Some(1),
            SortColumn::Gpu => Some(2),
            SortColumn::Disk => Some(3),
            SortColumn::Net => Some(4),
            _ => None,
        } {
            self.hero_metric_idx = sort_hero;
        }
        let hero_idx = self.hero_metric_idx.min(4);
        let tcp_only = state
            .latest
            .as_ref()
            .is_some_and(|s| s.summary.process_net_source == velt_core::ProcessNetSource::TcpOnly);
        let physical_io = state.latest.as_ref().is_some_and(|s| {
            s.summary.process_io_source == velt_core::ProcessIoSource::PhysicalDisk
        });

        // This headline ranks individual live processes system-wide, not filtered groups.
        let top_proc = state.latest.as_ref().and_then(|snap| {
            let mut best: Option<(&str, u32, i64, f64)> = None;
            for p in &snap.processes {
                if p.pid == 0 {
                    continue;
                }
                let score = match hero_idx {
                    0 => p.cpu_percent as f64,
                    1 => p.private_working_set as f64,
                    2 if snap.summary.gpu_status_for(p) == velt_core::RateStatus::Ready => {
                        p.gpu_percent as f64
                    }
                    2 => continue,
                    3 if physical_io && !snap.summary.process_rates_pending(p.into()) => {
                        p.disk_bytes_per_sec as f64
                    }
                    3 => continue,
                    _ if snap.summary.net_status_for(p.into()) == velt_core::RateStatus::Ready => {
                        p.net_bps as f64
                    }
                    _ => continue,
                };
                let display = p.name.strip_suffix(".exe").unwrap_or(p.name.as_str());
                if score > 0.0 && best.is_none_or(|b| score > b.3) {
                    best = Some((display, p.pid, p.create_time, score));
                }
            }
            best
        });

        let headline_y = r.y + if stage_h < 130.0 { 1.0 } else { 4.0 };
        let headline_max_w = (r.w - 2.0 * pad_x - 92.0).max(160.0);
        if self.sample_failure.is_some() || state.ctrl_frozen || state.paused {
            self.painter.draw_text(
                if self.sample_failure.is_some() {
                    velt_core::i18n::choose("上次采样", "Last snapshot")
                } else if state.ctrl_frozen {
                    velt_core::i18n::choose(
                        "按住 Ctrl 已冻结列表",
                        "List frozen while Ctrl is held",
                    )
                } else if is_en {
                    "View paused · monitoring continues"
                } else {
                    "已暂停列表刷新 · 后台仍在监控"
                },
                Rect::new(r.x + pad_x, headline_y, headline_max_w, 32.0),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
        } else if let Some((top_name, top_pid, created, _)) = top_proc {
            let lead_zh = match hero_idx {
                0 => "此刻最占 CPU 的是 ",
                1 => "此刻占内存最多的是 ",
                2 => "此刻最占显卡的是 ",
                3 => "此刻读写磁盘最多的是 ",
                _ if tcp_only => "当前可测 TCP 流量最高的是 ",
                _ => "此刻流量最大的是 ",
            };
            let lead_en = match hero_idx {
                0 => " is using the most CPU",
                1 => " is using the most memory",
                2 => " is using the most GPU",
                3 => " is using the disk the most",
                _ if tcp_only => " has the most observed TCP traffic",
                _ => " is using the most network",
            };
            if is_en {
                let name_w = self
                    .painter
                    .measure_text_width(top_name, FontStyle::Headline)
                    .min((headline_max_w * 0.45).max(80.0));
                let name_r = Rect::new(r.x + pad_x, headline_y, name_w + 4.0, 32.0);
                let name_hov = !self.any_overlay_open()
                    && !self.col_menu_open
                    && name_r.contains(self.hover_pos.0, self.hover_pos.1);
                let name_col = if name_hov { t.accent } else { t.text_1 };
                self.draw_headline_swap_text(top_name, name_r, FontStyle::Headline, &name_col);
                if name_hov {
                    self.painter.draw_line(
                        name_r.x,
                        name_r.y + 28.5,
                        name_r.x + name_w,
                        name_r.y + 28.5,
                        1.5,
                        &fade_color(t.accent, 0.55),
                    );
                }
                self.push_hit(name_r, UiAction::InspectInstance(top_pid, created));
                self.painter.draw_text(
                    lead_en,
                    Rect::new(
                        name_r.x + name_w,
                        headline_y,
                        (headline_max_w - name_w).max(60.0),
                        32.0,
                    ),
                    FontStyle::Headline,
                    TextAlign::Left,
                    &t.text_2,
                );
            } else {
                let lead_w = self
                    .painter
                    .measure_text_width(lead_zh, FontStyle::Headline);
                self.painter.draw_text(
                    lead_zh,
                    Rect::new(r.x + pad_x, headline_y, lead_w + 4.0, 32.0),
                    FontStyle::Headline,
                    TextAlign::Left,
                    &t.text_2,
                );
                let name_avail = (headline_max_w - lead_w).max(60.0);
                let name_w = self
                    .painter
                    .measure_text_width(top_name, FontStyle::Headline)
                    .min(name_avail);
                let name_r = Rect::new(r.x + pad_x + lead_w, headline_y, name_w + 4.0, 32.0);
                let name_hov = !self.any_overlay_open()
                    && !self.col_menu_open
                    && name_r.contains(self.hover_pos.0, self.hover_pos.1);
                let name_col = if name_hov { t.accent } else { t.text_1 };
                self.draw_headline_swap_text(top_name, name_r, FontStyle::Headline, &name_col);
                if name_hov {
                    self.painter.draw_line(
                        name_r.x,
                        name_r.y + 28.5,
                        name_r.x + name_w,
                        name_r.y + 28.5,
                        1.5,
                        &fade_color(t.accent, 0.55),
                    );
                }
                self.push_hit(name_r, UiAction::InspectInstance(top_pid, created));
            }
        } else {
            self.painter.draw_text(
                if hero_idx == 4 && tcp_only {
                    velt_core::i18n::choose(
                        "仅统计可读取的 TCP 连接",
                        "Only readable TCP connections are counted",
                    )
                } else if hero_idx == 3 && !physical_io {
                    velt_core::i18n::choose(
                        "当前无法按进程归因磁盘读写",
                        "Per-process disk activity unavailable",
                    )
                } else if is_en {
                    "Everything is calm"
                } else {
                    "一切平稳"
                },
                Rect::new(r.x + pad_x, headline_y, headline_max_w, 32.0),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
        }

        // Sub-meta line directly BELOW Headline on the left (matching Headline.tsx):
        // "{proc_n} processes · {threads} threads · {handles} handles · uptime {uptime}" + [1.0s] cadence pill
        let cadence_lbl = match self.sample_interval_ms {
            500 => "0.5s",
            2000 => "2.0s",
            _ => "1.0s",
        };
        let meta_text = if let Some(snap) = &state.latest {
            let s = &snap.summary;
            let proc_n = (s.process_count as usize).max(snap.processes.len());
            let handles_total = s.handle_count;
            let up = s.uptime_secs;
            let up_d = up / 86_400;
            let up_h = (up % 86_400) / 3_600;
            let up_m = (up % 3_600) / 60;
            if is_en {
                if up_d > 0 {
                    format_text(
                        &mut self.fmt_buf,
                        format_args!(
                            "{proc_n} processes · {} threads · {} handles · Up {up_d}d {up_h}h",
                            s.thread_count, handles_total
                        ),
                    )
                } else {
                    format_text(
                        &mut self.fmt_buf,
                        format_args!(
                            "{proc_n} processes · {} threads · {} handles · Up {up_h}h {up_m}m",
                            s.thread_count, handles_total
                        ),
                    )
                }
            } else if up_d > 0 {
                format_text(
                    &mut self.fmt_buf,
                    format_args!(
                        "{proc_n} 进程 · {} 线程 · {} 句柄 · 已运行 {up_d} 天 {up_h} 小时",
                        s.thread_count, handles_total
                    ),
                )
            } else {
                format_text(
                    &mut self.fmt_buf,
                    format_args!(
                        "{proc_n} 进程 · {} 线程 · {} 句柄 · 已运行 {up_h} 小时 {up_m} 分",
                        s.thread_count, handles_total
                    ),
                )
            }
        } else {
            "—"
        };
        let meta_max_w = (r.w - pad_x * 2.0 - 140.0).max(120.0);
        let meta_w = self
            .painter
            .measure_text_width(meta_text, FontStyle::SmallMono)
            .min(meta_max_w);
        let meta_y = headline_y + if stage_h < 130.0 { 28.0 } else { 30.0 };
        self.painter.draw_text(
            meta_text,
            Rect::new(r.x + pad_x, meta_y, meta_w + 4.0, 18.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_3,
        );
        // Inline [1.0s] cadence chip right after uptime (matching Headline.tsx)
        let cad_w = (self
            .painter
            .measure_text_width(cadence_lbl, FontStyle::SmallMono)
            + 12.0)
            .max(36.0);
        let cad_r = Rect::new(r.x + pad_x + meta_w + 10.0, meta_y, cad_w, 18.0);
        if cad_r.x + cad_r.w < r.x + r.w - pad_x - 64.0 {
            let cad_hov = !self.any_overlay_open()
                && !self.col_menu_open
                && cad_r.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.fill_rounded_rect(
                cad_r,
                5.0,
                &if state.paused {
                    fade_color(t.amber, 0.14)
                } else if cad_hov {
                    fade_color(t.ink, 0.08)
                } else {
                    fade_color(t.ink, 0.045)
                },
            );
            self.painter.draw_text(
                cadence_lbl,
                cad_r,
                FontStyle::SmallMono,
                TextAlign::Center,
                &if state.paused { t.amber } else { t.text_2 },
            );
            self.push_hit(cad_r, UiAction::TogglePause);
        }
        // Right-aligned clean "● Live" / "● Paused" LivePulse indicator
        let live_lbl = if self.sample_failure.is_some() {
            velt_core::i18n::choose("已过期", "Stale")
        } else if state.ctrl_frozen {
            velt_core::i18n::choose("已冻结", "Frozen")
        } else if state.paused {
            if is_en { "Resume" } else { "恢复实时" }
        } else if is_en {
            "Live"
        } else {
            "实时"
        };
        let live_w = (self.painter.measure_text_width(live_lbl, FontStyle::Small) + 22.0).max(52.0);
        let live_r = Rect::new(r.x + r.w - pad_x - live_w, headline_y + 2.0, live_w, 28.0);
        let live_hov = !self.any_overlay_open()
            && !self.col_menu_open
            && live_r.contains(self.hover_pos.0, self.hover_pos.1);
        if live_hov {
            self.painter
                .fill_rounded_rect(live_r, 11.0, &fade_color(t.ink, 0.06));
        }
        let cy = live_r.y + live_r.h * 0.5;
        if live_hov && !state.paused && self.sample_failure.is_none() && !state.ctrl_frozen {
            for offset in [5.0, 9.0] {
                self.painter.fill_rounded_rect(
                    Rect::new(live_r.x + offset, cy - 4.0, 2.0, 8.0),
                    1.0,
                    &t.ink,
                );
            }
        } else {
            self.painter.fill_circle(
                live_r.x + 8.0,
                cy,
                3.0,
                &if state.paused { t.amber } else { t.text_2 },
            );
        }
        self.painter.draw_text(
            live_lbl,
            Rect::new(live_r.x + 15.0, live_r.y, live_r.w - 17.0, live_r.h),
            FontStyle::Small,
            TextAlign::Left,
            &if state.paused { t.amber } else { t.text_2 },
        );
        if self.sample_failure.is_none() && !state.ctrl_frozen {
            self.push_hit(live_r, UiAction::TogglePause);
        }

        if self.metric_stage_rect.h <= 54.0 {
            return;
        }
        // 3. Copy 60-sample history ring buffers onto the stack (zero heap allocation).
        let mut cpu_hist_buf = [0.0f32; 60];
        let mut mem_hist_buf = [0.0f32; 60];
        let mut gpu_hist_buf = [0.0f32; 60];
        let mut dsk_hist_buf = [0.0f32; 60];
        let mut net_hist_buf = [0.0f32; 60];
        let cpu_hist = state.cpu_history.copy_values(&mut cpu_hist_buf);
        let mem_hist = state.mem_history.copy_values(&mut mem_hist_buf);
        let gpu_hist = state.gpu_history.copy_values(&mut gpu_hist_buf);
        let dsk_hist = state.disk_active_history.copy_values(&mut dsk_hist_buf);
        let net_hist = state.net_history.copy_values(&mut net_hist_buf);

        let metrics: [(&str, PerfMetric, usize, &[f32], f32); 5] = [
            ("CPU", PerfMetric::Cpu, 0, cpu_hist, 20.0),
            (sp.kpi_memory, PerfMetric::Memory, 1, mem_hist, 100.0),
            ("GPU", PerfMetric::Gpu, 4, gpu_hist, 20.0),
            (sp.kpi_disk, PerfMetric::Disk, 2, dsk_hist, 20.0),
            (sp.kpi_network, PerfMetric::Network, 3, net_hist, 0.1),
        ];
        let inset = if r.w < 760.0 { 8.0 } else { 20.0 };
        let card_h = if stage_h < 130.0 { 54.0 } else { 64.0 };
        let strip = Rect::new(
            r.x + inset,
            r.y + stage_h - card_h - 4.0,
            r.w - 2.0 * inset,
            card_h,
        );
        let glider = *self.metric_glider_index.get_or_insert(hero_idx as f32);
        let active = metric_cell(strip, metrics.len(), glider);
        if t.mode == ThemeMode::Light {
            self.painter.draw_shadow_rounded_rect(active, 12.0, 0.22);
        }
        self.painter.fill_rounded_rect(
            active,
            12.0,
            &if t.mode == ThemeMode::Light {
                fade_color(t.raised, 0.84)
            } else {
                fade_color(t.ink, 0.10)
            },
        );
        let labels = std::mem::take(&mut self.kpi_text);
        for (i, &(label, metric, key, history, floor)) in metrics.iter().enumerate() {
            let cell = metric_cell(strip, metrics.len(), i as f32);
            let selected = i == hero_idx;
            let hover = !self.any_overlay_open()
                && !self.col_menu_open
                && cell.contains(self.hover_pos.0, self.hover_pos.1);
            if hover && !selected {
                self.painter
                    .fill_rounded_rect(cell, 12.0, &fade_color(t.ink, 0.045));
            }
            let (value, detail) = &labels[key];
            self.draw_reading(
                i,
                cell,
                Reading {
                    label,
                    value,
                    detail,
                    history,
                    floor,
                },
                selected || hover,
                selected,
            );
            self.push_hit(cell, UiAction::SelectHeroMetric(i));
            if selected {
                let arrow = Rect::new(
                    cell.x + cell.w - 30.0,
                    cell.y + cell.h * 0.5 + 1.0,
                    26.0,
                    24.0,
                );
                let over_arrow = hover && arrow.contains(self.hover_pos.0, self.hover_pos.1);
                if over_arrow {
                    self.painter
                        .fill_rounded_rect(arrow, 6.0, &fade_color(t.ink, 0.08));
                }
                self.painter.draw_text(
                    "→",
                    arrow,
                    FontStyle::BodyMedium,
                    TextAlign::Center,
                    &if over_arrow { t.accent } else { t.text_2 },
                );
                self.push_hit(arrow, UiAction::JumpPerfMetric(metric));
            }
        }
        self.kpi_text = labels;

        let horizon_r = Rect::new(r.x, r.y + stage_h, r.w, horizon_h);
        let hero_hist = metrics[hero_idx].3;
        let floor = match hero_idx {
            0 | 2 => 42.0_f32,
            1 => 100.0_f32,
            3 => 24.0_f32,
            _ => 8.0_f32,
        };
        let hero_peak = hero_hist.iter().copied().fold(0.0_f32, f32::max);
        let hero_goal_max = (hero_peak * 1.12).max(floor);
        self.update_horizon_target(hero_hist, hero_goal_max);
        let hero_col = t.ink;
        self.painter.draw_horizon_curve(
            63,
            self.horizon_morph_rev,
            horizon_r,
            &self.horizon_curr,
            1.0,
            t.surface,
            hero_col,
            fade_color(hero_col, 0.22),
        );

        self.draw_horizon_annotations(horizon_r, hero_hist, hero_idx == 4);
    }

    pub(crate) fn draw_process_context_dock(&mut self, r: Rect, row: &ProcessRow) {
        let t = self.theme;
        self.painter.fill_rect(r, &t.panel);
        let top_y = r.y.round() + 0.5;
        self.painter
            .draw_line(r.x, top_y, r.x + r.w, top_y, 1.0, &t.border);

        let sp = &velt_core::i18n::strings().ui_processes;
        let btn_y = (r.y + (r.h - 26.0) * 0.5).round();
        let end_r = Rect::new(r.x + r.w - 18.0 - 76.0, btn_y, 76.0, 26.0);
        let sep_x = (end_r.x - 10.0).round() + 0.5;
        let mut cursor_x = sep_x - 10.0;

        let insp_r = Rect::new(cursor_x - 68.0, btn_y, 68.0, 26.0);
        self.draw_outline_btn(
            insp_r,
            sp.btn_inspector,
            self.drawer_open,
            false,
            UiAction::ToggleDrawer,
        );
        cursor_x = insp_r.x - 6.0;
        let eco_r = Rect::new(cursor_x - 72.0, btn_y, 72.0, 26.0);
        self.draw_outline_btn(
            eco_r,
            sp.btn_eco_mode,
            row.is_efficiency_mode,
            false,
            UiAction::SetEfficiencyModePid(row.pid, row.create_time, !row.is_efficiency_mode),
        );
        cursor_x = eco_r.x - 6.0;

        let susp_r = Rect::new(cursor_x - 64.0, btn_y, 64.0, 26.0);
        self.draw_outline_btn(
            susp_r,
            if row.is_suspended {
                sp.btn_resume
            } else {
                sp.btn_suspend
            },
            row.is_suspended,
            false,
            UiAction::ToggleSuspendSelected,
        );
        self.painter.draw_line(
            sep_x,
            btn_y + 5.0,
            sep_x,
            btn_y + 21.0,
            1.0,
            &t.border_strong,
        );
        self.draw_outline_btn(end_r, sp.btn_end_task, false, true, UiAction::EndSelected);

        let icon_r = Rect::new(r.x + 18.0, (r.y + (r.h - 18.0) * 0.5).round(), 18.0, 18.0);
        self.draw_process_icon(row.icon_exe_path(), icon_r);

        let info_x = icon_r.x + 26.0;
        let info_w = (susp_r.x - 12.0 - info_x).max(40.0);
        let mem_mb = row.memory_bytes as f64 / (1024.0 * 1024.0);
        let summary = format_text(
            &mut self.fmt_buf,
            format_args!(
                "{}  ·  PID {}  ·  CPU {:.1}%  ·  {:.1} MB",
                row.name,
                row.pid,
                Fixed::new(row.cpu_percent),
                Fixed::new(mem_mb)
            ),
        );
        self.painter.draw_text(
            summary,
            Rect::new(info_x, r.y, info_w, r.h),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_2,
        );
    }

    /// Count live processes, not the rows left after grouping or filtering.
    pub(crate) fn process_filter_counts(&mut self, state: &AppState) -> (bool, [usize; 5]) {
        if self.subbar_counts_key != Some(state.view_rev) {
            self.cached_subbar_counts = if let Some(snap) = state.latest.as_ref() {
                let mut app = 0usize;
                let mut bg = 0usize;
                let mut sys = 0usize;
                let mut high = 0usize;
                for p in &snap.processes {
                    if p.group == velt_core::ProcessGroup::App {
                        app += 1;
                    } else if p.group == velt_core::ProcessGroup::Background {
                        bg += 1;
                    }
                    if p.category == velt_core::ProcessCategory::Windows
                        || p.group == velt_core::ProcessGroup::System
                    {
                        sys += 1;
                    }
                    if p.cpu_percent >= 3.0 || p.private_working_set >= 512 * 1024 * 1024 {
                        high += 1;
                    }
                }
                (true, snap.processes.len(), app, bg, sys, high)
            } else {
                (false, 0, 0, 0, 0, 0)
            };
            self.subbar_counts_key = Some(state.view_rev);
        }
        let (ready, all, app, background, system, high) = self.cached_subbar_counts;
        (ready, [all, app, background, system, high])
    }

    #[inline(never)]
    pub(crate) fn draw_process_subbar(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        let line_y = (r.y + r.h).round() - 0.5;
        self.painter
            .draw_line(r.x, line_y, r.x + r.w, line_y, 1.0, &t.border);

        let (has_snap, [all_cnt, app_cnt, bg_cnt, sys_cnt, high_cnt]) =
            self.process_filter_counts(state);
        let sp = &velt_core::i18n::strings().ui_processes;
        let is_en = velt_core::i18n::is_en();
        let filters = [
            (ProcessFilter::All, sp.filter_all, all_cnt),
            (ProcessFilter::App, sp.filter_app, app_cnt),
            (ProcessFilter::Background, sp.filter_bg, bg_cnt),
            (ProcessFilter::System, sp.filter_system, sys_cnt),
            (ProcessFilter::HighUsage, sp.filter_high, high_cnt),
        ];
        let x = r.x + if r.w < 760.0 { 8.0 } else { 20.0 };
        let show_counts = has_snap && r.w >= if is_en { 800.0 } else { 680.0 };
        let mut labels_buf = [0u8; 192];
        let mut label_spans = [(0usize, 0usize); 5];
        let mut cur = 0usize;
        if show_counts {
            for (i, &(_, lbl, cnt)) in filters.iter().enumerate() {
                let s = format_text(&mut self.fmt_buf, format_args!("{lbl} {cnt}"));
                let n = s.len().min(labels_buf.len() - cur);
                labels_buf[cur..cur + n].copy_from_slice(&s.as_bytes()[..n]);
                label_spans[i] = (cur, cur + n);
                cur += n;
            }
        }
        let tab_label = |i: usize, fallback: &'static str| -> &str {
            if show_counts {
                let (a, b) = label_spans[i];
                std::str::from_utf8(&labels_buf[a..b]).unwrap_or(fallback)
            } else {
                fallback
            }
        };
        let tab_items: [_; 5] = std::array::from_fn(|i| {
            let label = tab_label(i, filters[i].1);
            let pad = if r.w < 760.0 { 14.0 } else { 22.0 };
            widgets::UnderlineTabItem {
                label,
                width: self
                    .painter
                    .measure_text_width(label, FontStyle::BodyMedium)
                    .ceil()
                    + pad,
                active: !state.leak_filter_only && state.filter == filters[i].0,
            }
        });
        let mut target_ul = widgets::draw_underline_tabs(
            &self.painter,
            &t,
            self.hover_pos,
            !self.any_overlay_open() && !self.col_menu_open,
            &mut self.hit_regions,
            x,
            r.y,
            r.h - 1.0,
            widgets::UnderlineTabsStyle {
                gap: 4.0,
                hover_radius: 0.0,
                active_font: FontStyle::BodyMedium,
                inactive_font: FontStyle::Body,
                hover_brighten: true,
                inactive_muted: false,
            },
            &tab_items,
            &mut |i| Some(UiAction::SetFilter(filters[i].0)),
        )
        .map_or((x + 8.0, 32.0), |(tx, tw)| {
            (tx + 8.0, (tw - 16.0).max(12.0))
        });

        let leak_count = state.leak_alerts().len();
        let tabs_end_x = x + tab_items.iter().map(|item| item.width + 4.0).sum::<f32>();
        let ctrl_y = (r.y + (r.h - 26.0) * 0.5).round();
        let mut left_tabs_right = tabs_end_x;
        if leak_count > 0 || state.leak_filter_only {
            let anom_w = self
                .painter
                .measure_text_width(sp.btn_anomaly, FontStyle::BodyMedium)
                + if show_counts { 42.0 } else { 14.0 };
            if tabs_end_x + anom_w <= r.x + r.w - 104.0 {
                let anom_r = Rect::new(tabs_end_x, r.y, anom_w, r.h - 1.0);
                left_tabs_right = anom_r.x + anom_r.w;
                let anom_lbl = if show_counts {
                    format_text(
                        &mut self.fmt_buf,
                        format_args!("{} {leak_count}", sp.btn_anomaly),
                    )
                } else {
                    sp.btn_anomaly
                };
                self.painter.draw_text(
                    anom_lbl,
                    anom_r,
                    if state.leak_filter_only {
                        FontStyle::BodyMedium
                    } else {
                        FontStyle::Small
                    },
                    TextAlign::Center,
                    &t.amber,
                );
                self.push_hit(anom_r, UiAction::ToggleLeakFilter);
                if state.leak_filter_only {
                    target_ul = (anom_r.x + 8.0, (anom_r.w - 16.0).max(12.0));
                }
            }
        }

        self.filter_underline_target = target_ul;
        let ul_x = *self.filter_underline_x.get_or_insert(target_ul.0);
        let ul_w = *self.filter_underline_w.get_or_insert(target_ul.1);
        self.painter.fill_rounded_rect(
            Rect::new(ul_x.round(), r.y + r.h - 2.5, ul_w.round(), 2.0),
            1.0,
            &if state.leak_filter_only {
                t.amber
            } else {
                t.accent
            },
        );

        // Keep the display controls outside both the horizontally scrolling
        // table and the inspector so that users can always switch back.
        let view_label = if state.tree_view {
            sp.btn_view_tree
        } else {
            sp.btn_view
        };
        let view_w = self
            .painter
            .measure_text_width(view_label, FontStyle::Body)
            .ceil()
            + 18.0;
        let view = Rect::new(r.x + r.w - view_w - 14.0, ctrl_y, view_w, 26.0);
        let hovered = !self.any_overlay_open() && view.contains(self.hover_pos.0, self.hover_pos.1);
        if hovered || self.col_menu_open || state.tree_view {
            self.painter
                .fill_rounded_rect(view, 6.0, &fade_color(t.ink, 0.07));
        }
        self.painter.draw_text(
            view_label,
            view,
            FontStyle::Body,
            TextAlign::Center,
            &t.text_2,
        );
        self.push_hit(view, UiAction::ToggleColMenu);
        self.col_menu_anchor = view;
        let (grouped, each) = if is_en {
            ("Grouped", "Each process")
        } else {
            ("分组", "逐个")
        };
        let first_w = self
            .painter
            .measure_text_width(grouped, FontStyle::Small)
            .ceil()
            + 22.0;
        let mode_w = first_w
            + self
                .painter
                .measure_text_width(each, FontStyle::Small)
                .ceil()
            + 30.0;
        let mode_x = view.x - mode_w - 8.0;
        let mut tools_x = view.x;
        if mode_x >= left_tabs_right + 4.0 {
            let normal = state.mode == ViewMode::Normal;
            self.draw_segmented_two(
                Rect::new(mode_x, ctrl_y - 1.0, mode_w, 28.0),
                first_w,
                grouped,
                each,
                normal,
                if normal { 0.0 } else { 1.0 },
                UiAction::SetMode(ViewMode::Normal),
                UiAction::SetMode(ViewMode::Pro),
            );
            tools_x = mode_x;
        }
        let hover_paused = self.is_process_hover_sort_paused();
        if (state.ctrl_frozen || hover_paused) && !state.paused {
            let (freeze_w, freeze_lbl) = if state.ctrl_frozen {
                (132.0, sp.badge_ctrl_frozen)
            } else {
                (96.0, sp.badge_sort_paused)
            };
            let freeze_x = tools_x - 12.0 - freeze_w;
            if freeze_x >= left_tabs_right + 8.0 {
                let freeze_r = Rect::new(freeze_x, ctrl_y + 1.0, freeze_w, 24.0);
                self.painter.fill_rounded_rect(
                    freeze_r,
                    12.0,
                    &D2D1_COLOR_F {
                        r: t.amber.r,
                        g: t.amber.g,
                        b: t.amber.b,
                        a: 0.10,
                    },
                );
                self.painter.stroke_rounded_rect(
                    freeze_r,
                    12.0,
                    1.0,
                    &D2D1_COLOR_F {
                        r: t.amber.r,
                        g: t.amber.g,
                        b: t.amber.b,
                        a: 0.35,
                    },
                );
                self.painter
                    .fill_circle(freeze_r.x + 10.0, freeze_r.y + 12.0, 2.5, &t.amber);
                self.painter.draw_text(
                    freeze_lbl,
                    Rect::new(freeze_r.x + 17.0, freeze_r.y, freeze_r.w - 22.0, freeze_r.h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );
            }
        }
    }

    pub(crate) fn compute_process_column_widths(
        &self,
        hdr_w: f32,
        is_pro: bool,
    ) -> ProcessColumnWidths {
        let pid = self.col_w(0, 0, 60.0);
        let status = if self.show_col_status {
            self.col_w(0, 1, 78.0)
        } else {
            0.0
        };
        // Give resource columns a share of spare width instead of piling all
        // five readings against the right edge. Explicit drag widths win.
        let extra = extra_cols_total_width(self.proc_extra_cols);
        let spread = ((hdr_w - extra - 720.0) * 0.09).clamp(0.0, 72.0).floor();
        let cpu = self.col_w(0, 2, 64.0 + spread);
        let gpu = if self.show_col_gpu {
            self.col_w(0, 3, 56.0 + spread)
        } else {
            0.0
        };
        let mem = self.col_w(0, 4, 84.0 + spread);
        let disk = if self.show_col_disk {
            self.col_w(0, 5, 84.0 + spread)
        } else {
            0.0
        };
        let net = if self.show_col_net {
            self.col_w(0, 6, 84.0 + spread)
        } else {
            0.0
        };
        let thr = if self.show_col_threads {
            self.col_w(0, 7, 142.0).max(120.0)
        } else {
            0.0
        };
        let port = if is_pro { 58.0 } else { 0.0 };
        let fixed = pid + status + cpu + gpu + mem + disk + net + thr + port + extra;
        // The horizontal scroller already handles persisted and optional columns.
        // Preserve enough room for the expand affordance, icon and a useful name.
        let name = (hdr_w - fixed).max(154.0);
        ProcessColumnWidths {
            name,
            pid,
            status,
            cpu,
            gpu,
            mem,
            disk,
            net,
            thr,
            port,
        }
    }

    #[inline(never)]
    pub(crate) fn draw_process_list(
        &mut self,
        r: Rect,
        state: &AppState,
        items: &[ProcessListItem],
        is_pro: bool,
    ) {
        let t = self.theme;
        let viewport = r;
        let header_hits = self.hit_regions.len();
        let header_dbl = self.dbl_regions.len();
        let header_rclick = self.rclick_regions.len();
        let _table_clip = self.painter.push_clip(viewport);
        const PROC_COLHDR_H: f32 = 46.0;
        let mut hdr_r = Rect::new(
            r.x + 20.0,
            r.y + 2.0,
            (r.w - 40.0).max(40.0),
            PROC_COLHDR_H - 2.0,
        );

        let cols = self.compute_process_column_widths(hdr_r.w, is_pro);
        let content_w = cols.name
            + cols.pid
            + cols.status
            + cols.cpu
            + cols.gpu
            + cols.mem
            + cols.disk
            + cols.net
            + cols.thr
            + cols.port
            + extra_cols_total_width(self.proc_extra_cols)
            + 40.0;
        self.process_hscroll.viewport = viewport;
        self.process_hscroll.content_w = content_w;
        self.process_hscroll.offset = self
            .process_hscroll
            .offset
            .clamp(0.0, self.process_hscroll.max_scroll());
        let scroll_x = self.process_hscroll.offset.round();
        let bar_h = if content_w > viewport.w { 14.0 } else { 0.0 };
        let r = Rect::new(
            viewport.x - scroll_x,
            viewport.y,
            content_w,
            viewport.h - bar_h,
        );
        hdr_r.x -= scroll_x;
        hdr_r.w = content_w - 40.0;
        let (name_w, pid_w, status_w, cpu_w, gpu_w, mem_w, disk_w, net_w, thr_w, port_w) = (
            cols.name,
            cols.pid,
            cols.status,
            cols.cpu,
            cols.gpu,
            cols.mem,
            cols.disk,
            cols.net,
            cols.thr,
            cols.port,
        );

        // Active sort column vertical tint band spanning from header down through rows (Processes.tsx `tint`).
        let tint_col_rect = {
            let mut tx = hdr_r.x + name_w + pid_w;
            if self.show_col_status {
                tx += status_w;
            }
            let cpu_x = tx;
            tx += cpu_w;
            let gpu_x = tx;
            if self.show_col_gpu {
                tx += gpu_w;
            }
            let mem_x = tx;
            tx += mem_w;
            let disk_x = tx;
            if self.show_col_disk {
                tx += disk_w;
            }
            let net_x = tx;
            match state.sort {
                SortColumn::Cpu => Some((cpu_x, cpu_w)),
                SortColumn::Gpu if self.show_col_gpu => Some((gpu_x, gpu_w)),
                SortColumn::Memory => Some((mem_x, mem_w)),
                SortColumn::Disk if self.show_col_disk => Some((disk_x, disk_w)),
                SortColumn::Net if self.show_col_net => Some((net_x, net_w)),
                SortColumn::Threads if self.show_col_threads => Some((net_x + net_w, thr_w)),
                _ => None,
            }
        };
        if let Some((tx, tw)) = tint_col_rect {
            let tint_a = if t.mode == ThemeMode::Dark {
                0.048
            } else {
                0.036
            };
            self.painter.fill_rounded_rect(
                Rect::new(tx.round(), hdr_r.y, tw.round(), (r.h - 2.0).max(1.0)),
                10.0,
                &fade_color(t.ink, tint_a),
            );
        }

        // Stack-formatted live totals for the two-line metric column headers (totals embedded in headers).
        let mut tot_bufs = [[0u8; 20]; 5];
        let mut tot_lens = [0usize; 5];
        let copy_tot = |dst: &mut [u8], s: &str| -> usize {
            let n = s.len().min(dst.len());
            dst[..n].copy_from_slice(&s.as_bytes()[..n]);
            n
        };
        if let Some(snap) = &state.latest {
            let s = &snap.summary;
            let c_str = s.cpu_rate().map_or("—", |v| {
                format_text(&mut self.fmt_buf, format_args!("{:.1}%", Fixed::new(v)))
            });
            tot_lens[0] = copy_tot(&mut tot_bufs[0], c_str);
            let g_str = s.widget_gpu_rate().map_or("—", |v| {
                format_text(&mut self.fmt_buf, format_args!("{:.0}%", Fixed::new(v)))
            });
            tot_lens[1] = copy_tot(&mut tot_bufs[1], g_str);
            let m_str =
                format_mem_unit_into(&mut self.fmt_buf, s.memory_used_bytes, self.byte_unit);
            tot_lens[2] = copy_tot(&mut tot_bufs[2], m_str);
            let d_str = if s.process_io_source == velt_core::ProcessIoSource::PhysicalDisk
                && s.disk_throughput_available
            {
                format_rate_unit_into(
                    &mut self.fmt_buf,
                    s.disk_total_bytes_per_sec,
                    self.byte_unit,
                )
            } else {
                "—"
            };
            tot_lens[3] = copy_tot(&mut tot_bufs[3], d_str);
            let n_str = s
                .network_rates()
                .filter(|_| s.process_net_source == velt_core::ProcessNetSource::Etw)
                .map_or("—", |(rx, tx)| {
                    format_rate_unit_into(&mut self.fmt_buf, rx.saturating_add(tx), self.byte_unit)
                });
            tot_lens[4] = copy_tot(&mut tot_bufs[4], n_str);
        } else {
            for k in 0..5 {
                tot_lens[k] = copy_tot(&mut tot_bufs[k], "—");
            }
        }
        let tot_total_h = 22.0;
        let tot_lbl_y = hdr_r.y + tot_total_h;
        let tot_lbl_h = (hdr_r.h - tot_total_h).max(16.0);

        let i18n = velt_core::i18n::strings();
        let sp = &i18n.ui_processes;
        let sperf = &i18n.ui_performance;
        let mut label_buf = std::mem::take(&mut self.label_buf);
        let name_label = if state.search_query.trim().is_empty() {
            sp.col_name
        } else {
            let shown = items
                .iter()
                .filter(|i| i.category_header.is_none() && !i.is_group_child)
                .count();
            let unit = if is_pro {
                sp.col_name_unit_pro
            } else {
                sp.col_name_unit_simple
            };
            format_text(
                &mut label_buf,
                format_args!("{}{}{shown} {unit}", sp.col_name, sp.col_name_match_mid),
            )
        };
        self.draw_sortable_col_header(
            state,
            SortColumn::Name,
            name_label,
            Rect::new(hdr_r.x, tot_lbl_y, name_w, tot_lbl_h),
            FontStyle::Body,
            TextAlign::Left,
            false,
            true,
        );
        self.label_buf = label_buf;
        let mut cx = hdr_r.x + name_w;
        let cur = ColSide {
            col_idx: 0,
            default_w: 60.0,
            min_w: 56.0,
            max_w: 320.0,
        };
        self.push_col_divider(cx, hdr_r, 0, None, Some(cur));
        let mut prev_col: Option<ColSide> = Some(cur);
        self.draw_sortable_col_header(
            state,
            SortColumn::Pid,
            "PID",
            Rect::new(cx, tot_lbl_y, pid_w, tot_lbl_h),
            FontStyle::SmallMono,
            TextAlign::Center,
            true,
            true,
        );
        cx += pid_w;
        if self.show_col_status {
            let cur = ColSide {
                col_idx: 1,
                default_w: 78.0,
                min_w: 56.0,
                max_w: 320.0,
            };
            self.push_col_divider(cx, hdr_r, 0, prev_col, Some(cur));
            prev_col = Some(cur);
            self.draw_sortable_col_header(
                state,
                SortColumn::Status,
                sp.col_status,
                Rect::new(cx, tot_lbl_y, status_w, tot_lbl_h),
                FontStyle::Small,
                TextAlign::Center,
                true,
                true,
            );
            cx += status_w;
        }
        let cpu_col = ColSide {
            col_idx: 2,
            default_w: cpu_w,
            min_w: 56.0,
            max_w: 320.0,
        };
        self.push_col_divider(cx, hdr_r, 0, prev_col, Some(cpu_col));
        prev_col = Some(cpu_col);
        {
            let tot = std::str::from_utf8(&tot_bufs[0][..tot_lens[0]]).unwrap_or("—");
            let active = state.sort == SortColumn::Cpu;
            self.painter.draw_text(
                tot,
                Rect::new(cx, hdr_r.y + 2.0, cpu_w, tot_total_h),
                FontStyle::BodyMedium,
                TextAlign::Center,
                &if active { t.text_1 } else { t.text_2 },
            );
            self.push_hit(
                Rect::new(cx, hdr_r.y, cpu_w, tot_total_h),
                UiAction::SortBy(SortColumn::Cpu),
            );
        }
        self.draw_sortable_col_header(
            state,
            SortColumn::Cpu,
            "CPU",
            Rect::new(cx, tot_lbl_y, cpu_w, tot_lbl_h),
            FontStyle::Small,
            TextAlign::Center,
            true,
            true,
        );
        cx += cpu_w;
        if self.show_col_gpu {
            let cur = ColSide {
                col_idx: 3,
                default_w: gpu_w,
                min_w: 56.0,
                max_w: 320.0,
            };
            self.push_col_divider(cx, hdr_r, 0, prev_col, Some(cur));
            prev_col = Some(cur);
            {
                let tot = std::str::from_utf8(&tot_bufs[1][..tot_lens[1]]).unwrap_or("—");
                let active = state.sort == SortColumn::Gpu;
                self.painter.draw_text(
                    tot,
                    Rect::new(cx, hdr_r.y + 2.0, gpu_w, tot_total_h),
                    FontStyle::BodyMedium,
                    TextAlign::Center,
                    &if active { t.text_1 } else { t.text_2 },
                );
                self.push_hit(
                    Rect::new(cx, hdr_r.y, gpu_w, tot_total_h),
                    UiAction::SortBy(SortColumn::Gpu),
                );
            }
            self.draw_sortable_col_header(
                state,
                SortColumn::Gpu,
                "GPU",
                Rect::new(cx, tot_lbl_y, gpu_w, tot_lbl_h),
                FontStyle::Small,
                TextAlign::Center,
                true,
                true,
            );
            cx += gpu_w;
        }
        let mem_col = ColSide {
            col_idx: 4,
            default_w: mem_w,
            min_w: 56.0,
            max_w: 320.0,
        };
        self.push_col_divider(cx, hdr_r, 0, prev_col, Some(mem_col));
        prev_col = Some(mem_col);
        {
            let tot = std::str::from_utf8(&tot_bufs[2][..tot_lens[2]]).unwrap_or("—");
            let active = state.sort == SortColumn::Memory;
            self.painter.draw_text(
                tot,
                Rect::new(cx, hdr_r.y + 2.0, mem_w, tot_total_h),
                FontStyle::BodyMedium,
                TextAlign::Center,
                &if active { t.text_1 } else { t.text_2 },
            );
            self.push_hit(
                Rect::new(cx, hdr_r.y, mem_w, tot_total_h),
                UiAction::SortBy(SortColumn::Memory),
            );
        }
        let mem_has_right =
            self.show_col_disk || self.show_col_net || self.show_col_threads || is_pro;
        self.draw_sortable_col_header(
            state,
            SortColumn::Memory,
            sp.col_memory,
            Rect::new(cx, tot_lbl_y, mem_w, tot_lbl_h),
            FontStyle::Small,
            TextAlign::Center,
            true,
            mem_has_right,
        );
        cx += mem_w;
        if self.show_col_disk {
            let cur = ColSide {
                col_idx: 5,
                default_w: disk_w,
                min_w: 56.0,
                max_w: 320.0,
            };
            self.push_col_divider(cx, hdr_r, 0, prev_col, Some(cur));
            prev_col = Some(cur);
            {
                let tot = std::str::from_utf8(&tot_bufs[3][..tot_lens[3]]).unwrap_or("—");
                let active = state.sort == SortColumn::Disk;
                self.painter.draw_text(
                    tot,
                    Rect::new(cx, hdr_r.y + 2.0, disk_w, tot_total_h),
                    FontStyle::BodyMedium,
                    TextAlign::Center,
                    &if active { t.text_1 } else { t.text_2 },
                );
                self.push_hit(
                    Rect::new(cx, hdr_r.y, disk_w, tot_total_h),
                    UiAction::SortBy(SortColumn::Disk),
                );
            }
            let disk_has_right = self.show_col_net || self.show_col_threads || is_pro;
            self.draw_sortable_col_header(
                state,
                SortColumn::Disk,
                state
                    .latest
                    .as_ref()
                    .map_or(velt_core::ProcessIoSource::Unknown, |s| {
                        s.summary.process_io_source
                    })
                    .label(),
                Rect::new(cx, tot_lbl_y, disk_w, tot_lbl_h),
                FontStyle::Small,
                TextAlign::Center,
                true,
                disk_has_right,
            );
            cx += disk_w;
        }
        if self.show_col_net {
            let cur = ColSide {
                col_idx: 6,
                default_w: net_w,
                min_w: 56.0,
                max_w: 320.0,
            };
            self.push_col_divider(cx, hdr_r, 0, prev_col, Some(cur));
            prev_col = Some(cur);
            {
                let tot = std::str::from_utf8(&tot_bufs[4][..tot_lens[4]]).unwrap_or("—");
                let active = state.sort == SortColumn::Net;
                self.painter.draw_text(
                    tot,
                    Rect::new(cx, hdr_r.y + 2.0, net_w, tot_total_h),
                    FontStyle::BodyMedium,
                    TextAlign::Center,
                    &if active { t.text_1 } else { t.text_2 },
                );
                self.push_hit(
                    Rect::new(cx, hdr_r.y, net_w, tot_total_h),
                    UiAction::SortBy(SortColumn::Net),
                );
            }
            let net_has_right = self.show_col_threads || is_pro;
            self.draw_sortable_col_header(
                state,
                SortColumn::Net,
                state
                    .latest
                    .as_ref()
                    .map_or(Default::default(), |s| s.summary.process_net_source)
                    .label(),
                Rect::new(cx, tot_lbl_y, net_w, tot_lbl_h),
                FontStyle::Small,
                TextAlign::Center,
                true,
                net_has_right,
            );
            cx += net_w;
        }
        if self.show_col_threads {
            let cur = ColSide {
                col_idx: 7,
                default_w: 142.0,
                min_w: 120.0,
                max_w: 320.0,
            };
            self.push_col_divider(cx, hdr_r, 0, prev_col, Some(cur));
            if let Some(snap) = &state.latest {
                let s = &snap.summary;
                let total = format_text(
                    &mut self.fmt_buf,
                    format_args!("{} / {}", s.thread_count, s.handle_count),
                );
                self.painter.draw_text(
                    total,
                    Rect::new(cx, hdr_r.y + 2.0, thr_w - 10.0, tot_total_h),
                    FontStyle::BodyMedium,
                    TextAlign::Right,
                    &t.text_2,
                );
                self.push_hit(
                    Rect::new(cx, hdr_r.y, thr_w, tot_total_h),
                    UiAction::SortBy(SortColumn::Threads),
                );
            }
            self.draw_sortable_col_header(
                state,
                SortColumn::Threads,
                sp.col_threads,
                Rect::new(cx, tot_lbl_y, thr_w, tot_lbl_h),
                FontStyle::Small,
                TextAlign::Right,
                true,
                is_pro,
            );
            cx += thr_w;
        }
        if is_pro {
            self.draw_static_col_divider(cx, hdr_r);
            self.draw_sortable_col_header(
                state,
                SortColumn::Port,
                sp.col_ports,
                Rect::new(cx, tot_lbl_y, port_w, tot_lbl_h),
                FontStyle::Small,
                TextAlign::Center,
                true,
                self.proc_extra_cols != 0,
            );
            cx += port_w;
        }
        if self.proc_extra_cols != 0 {
            for spec in EXTRA_PROC_COLS {
                if (self.proc_extra_cols & spec.bit) == 0 {
                    continue;
                }
                self.draw_static_col_divider(cx, hdr_r);
                self.painter.draw_text(
                    spec.label(),
                    Rect::new(cx + 4.0, tot_lbl_y, (spec.width - 8.0).max(16.0), tot_lbl_h),
                    FontStyle::Small,
                    spec.align,
                    &t.text_3,
                );
                cx += spec.width;
            }
        }
        let hdr_bot_y = (r.y + PROC_COLHDR_H).round() - 0.5;
        self.painter.draw_line(
            hdr_r.x,
            hdr_bot_y,
            hdr_r.x + hdr_r.w,
            hdr_bot_y,
            1.0,
            &t.border,
        );
        let hdr_title_start = self.context_titles.len();
        self.context_titles.push_str(sp.ctx_title_columns);
        self.rclick_regions.push(RClickRegion {
            rect: hdr_r,
            title: hdr_title_start..self.context_titles.len(),
            target: ContextTarget::ProcessHeader,
        });

        self.clip_regions_since(header_hits, header_dbl, header_rclick, viewport);
        self.col_dividers.retain(|d| {
            d.table_id != 0 || (d.x >= viewport.x + 5.0 && d.x <= viewport.x + viewport.w - 5.0)
        });
        let list_y = r.y + PROC_COLHDR_H;
        let list_h = (r.y + r.h - list_y).max(1.0);
        self.list_scroll.viewport = Rect::new(viewport.x, list_y, viewport.w, list_h);
        let stride = self.row_height() + 1.0;
        let branch = self.process_disclosure_layout(items, stride, state);
        let disclosure = branch.and(self.proc_expand_anim.take());
        let extent = disclosure.as_ref().map_or(0.0, |d| d.layout_extent(branch));
        self.list_scroll.content_h = items.len() as f32 * stride + 8.0 + extent;
        self.clamp_list_scroll(list_h, self.list_scroll.content_h);

        // Find #1 Peak row index per metric column (non-child rows, zero heap allocation).
        let (mut pk_cpu, mut pk_gpu, mut pk_mem, mut pk_dsk, mut pk_net) = (
            (usize::MAX, 0.05_f64),
            (usize::MAX, 0.1_f64),
            (usize::MAX, 1024.0 * 1024.0_f64),
            (usize::MAX, 1024.0_f64),
            (usize::MAX, 1024.0_f64),
        );
        for (idx, it) in items.iter().enumerate() {
            if it.category_header.is_some() || it.is_group_child {
                continue;
            }
            let rw = &it.row;
            if rw.cpu_percent as f64 > pk_cpu.1 {
                pk_cpu = (idx, rw.cpu_percent as f64);
            }
            if rw.gpu_percent as f64 > pk_gpu.1 {
                pk_gpu = (idx, rw.gpu_percent as f64);
            }
            if rw.memory_bytes as f64 > pk_mem.1 {
                pk_mem = (idx, rw.memory_bytes as f64);
            }
            if rw.disk_bytes_per_sec as f64 > pk_dsk.1 {
                pk_dsk = (idx, rw.disk_bytes_per_sec as f64);
            }
            if rw.net_bps as f64 > pk_net.1 {
                pk_net = (idx, rw.net_bps as f64);
            }
        }
        let ink_load = |intensity: f32| -> D2D1_COLOR_F {
            let l = intensity.clamp(0.0, 1.0);
            D2D1_COLOR_F {
                r: t.text_3.r + (t.text_1.r - t.text_3.r) * l,
                g: t.text_3.g + (t.text_1.g - t.text_3.g) * l,
                b: t.text_3.b + (t.text_1.b - t.text_3.b) * l,
                a: t.text_3.a + (t.text_1.a - t.text_3.a) * l,
            }
        };

        self.start_process_table_frame(
            self.list_scroll.viewport,
            self.list_scroll.offset,
            branch.is_some(),
        );
        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let viewport = self.list_scroll.viewport;
        let _clip = self.painter.push_clip(viewport);
        let mut branch_frame = table_disclosure::BranchFrame::new(branch, viewport);
        let row_iter =
            crate::table_disclosure::process_paint_rows(items, disclosure.as_ref(), branch);
        // Start at the first visible row when no branch changes vertical geometry.
        let first = if branch.is_some() {
            0
        } else {
            (self.list_scroll.offset / stride).floor().max(0.0) as usize
        };
        let mut rows = row_iter.enumerate().skip(first).peekable();
        while let Some((offset_i, item)) = rows.next() {
            let base_ry = list_y + 2.0 + offset_i as f32 * stride - self.list_scroll.offset;
            let frame = branch_frame.row(offset_i, base_ry, self.row_height());
            let ry = self.process_motion.row(item, frame.y, stride).round();
            if ry + self.row_height() < list_y {
                continue;
            }
            if frame.y > r.y + r.h {
                if frame.suppress_hits {
                    continue;
                }
                break;
            }
            if frame.opacity <= 0.0 || frame.crop.is_some_and(|r| r.h <= 0.0) {
                continue;
            }
            let _row_clip = frame.crop.map(|r| self.painter.push_clip(r));
            let _opacity = frame.opacity_layer(&self.painter);
            let checkpoint = frame.checkpoint(self);
            if (ry - frame.y.round()).abs() >= 1.0 {
                self.painter
                    .fill_rect(Rect::new(r.x + 10.0, ry, r.w - 22.0, stride), &t.surface);
            }
            if let Some(header) = item.category_header {
                let rr = Rect::new(r.x + 10.0, ry, r.w - 22.0, self.row_height());
                let hovered = !self.any_overlay_open()
                    && !self.col_menu_open
                    && rr.contains(self.hover_pos.0, self.hover_pos.1);
                self.push_hit(rr, UiAction::ToggleCategory(header.category));
                if hovered {
                    self.painter.fill_rounded_rect(rr, 8.0, &t.hover);
                }
                let cat_chev_t = frame.chevron.unwrap_or(f32::from(!header.collapsed));
                widgets::draw_chevron_t(
                    &self.painter,
                    Rect::new(rr.x + 10.0, rr.y, 18.0, rr.h),
                    cat_chev_t,
                    if hovered { t.text_1 } else { t.text_2 },
                );
                let label = format_text(
                    &mut self.fmt_buf,
                    format_args!("{} ({})", header.category.label(), header.count),
                );
                self.painter.draw_text(
                    label,
                    Rect::new(rr.x + 28.0, rr.y, (rr.w - 40.0).max(60.0), rr.h),
                    FontStyle::BodyMedium,
                    TextAlign::Left,
                    &t.text_2,
                );
                let line_y = (rr.y + rr.h).round() - 0.5;
                self.painter.draw_line(
                    rr.x + 10.0,
                    line_y,
                    rr.x + rr.w - 10.0,
                    line_y,
                    1.0,
                    &t.border,
                );
                continue;
            }
            let row = &item.row;
            let rr = Rect::new(r.x + 10.0, ry, r.w - 22.0, self.row_height());
            let identity = item.focus_key(state.mode);
            if let Some((pid, created)) = identity {
                self.push_hit(rr, UiAction::SelectProcess(pid, created));
            } else if item.has_children {
                self.push_hit(rr, UiAction::ToggleExpandPid(row.pid));
            }
            let ctx_selected = identity.is_some() && self.context_process_instance() == identity;
            let selected =
                identity.is_some() && (state.selected_process == identity || ctx_selected);
            let hovered = !self.any_overlay_open()
                && !self.col_menu_open
                && rr.contains(self.hover_pos.0, self.hover_pos.1);

            if selected {
                self.painter.fill_rounded_rect(rr, 8.0, &t.selected);
                if ctx_selected {
                    self.draw_row_accent(rr);
                }
            } else if item.lifecycle == LifecycleState::New {
                self.painter.fill_rounded_rect(
                    rr,
                    8.0,
                    &D2D1_COLOR_F {
                        r: 0.09,
                        g: 0.64,
                        b: 0.29,
                        a: 0.11,
                    },
                );
            } else if item.lifecycle == LifecycleState::Exited {
                self.painter.fill_rounded_rect(
                    rr,
                    8.0,
                    &D2D1_COLOR_F {
                        r: 0.86,
                        g: 0.15,
                        b: 0.15,
                        a: 0.10,
                    },
                );
            } else if hovered {
                self.painter.fill_rounded_rect(rr, 8.0, &t.hover);
            } else if item.is_group_child {
                self.painter.fill_rounded_rect(
                    rr,
                    8.0,
                    &fade_color(
                        t.ink,
                        if t.mode == ThemeMode::Dark {
                            0.028
                        } else {
                            0.022
                        },
                    ),
                );
            }

            let indent = if item.is_group_child {
                22.0
            } else if state.tree_view {
                (row.depth as f32) * 16.0
            } else {
                0.0
            };
            let cell_x = rr.x + 10.0 + indent;

            let show_left_chev = item.has_children;
            if show_left_chev {
                let chev_r = Rect::new(cell_x, rr.y + (rr.h - 18.0) * 0.5, 18.0, 18.0);
                let chev_hit = Rect::new(cell_x - 4.0, rr.y + 2.0, 24.0, (rr.h - 4.0).max(18.0));
                let chev_hovered = !self.any_overlay_open()
                    && !self.col_menu_open
                    && chev_hit.contains(self.hover_pos.0, self.hover_pos.1);
                if chev_hovered {
                    self.painter.fill_rounded_rect(chev_r, 5.0, &t.hover);
                }
                let grp_chev_t = frame.chevron.unwrap_or(f32::from(item.is_expanded));
                widgets::draw_chevron_t(
                    &self.painter,
                    chev_r,
                    grp_chev_t,
                    if chev_hovered { t.text_1 } else { t.text_2 },
                );
                self.push_hit(chev_hit, UiAction::ToggleExpandPid(row.pid));
            } else if item.is_group_child || (state.tree_view && row.depth > 0) {
                // Crisp vector tree connector (├─ / └─) + dot aligned to parent icon center (Processes.tsx)
                let is_last_child = rows.peek().is_none_or(|(_, nxt)| {
                    !nxt.is_group_child && !(state.tree_view && nxt.row.depth >= row.depth)
                });
                let tree_x = (rr.x + 19.0).round() + 0.5;
                let mid_y = (rr.y + rr.h * 0.5).round() + 0.5;
                let line_col = fade_color(t.ink, 0.16);
                self.painter.draw_line(
                    tree_x,
                    rr.y,
                    tree_x,
                    if is_last_child { mid_y } else { rr.y + rr.h },
                    1.0,
                    &line_col,
                );
                self.painter
                    .draw_line(tree_x, mid_y, cell_x + 10.0, mid_y, 1.0, &line_col);
                self.painter.fill_circle(
                    cell_x + 13.0,
                    mid_y,
                    2.4,
                    &if hovered {
                        fade_color(t.accent, 0.80)
                    } else {
                        fade_color(t.ink, 0.30)
                    },
                );
            }

            let icon_offset = 20.0;
            let icon_r = Rect::new(cell_x + icon_offset, rr.y + 9.0, 18.0, 18.0);
            self.draw_process_icon(row.icon_exe_path(), icon_r);
            let aggregate = !is_pro && !item.is_group_child && row.child_count > 1;
            let anomaly_count = state.anomaly_count_for_row(row, aggregate);
            let is_watched =
                state
                    .process_watch
                    .is_watching_instance(&row.exe_path, row.pid, row.create_time);
            let inline_icons_w =
                if is_watched { 18.0 } else { 0.0 } + if anomaly_count > 0 { 18.0 } else { 0.0 };

            let is_webview_attributed = row.is_webview_attributed(item.is_group_child);
            #[cfg(feature = "plus")]
            let ppl_badge = self
                .process_protection(row.pid, row.create_time)
                .and_then(|prot| crate::plus::pages::protection_badge(&prot));
            let (primary, secondary_exe) = if is_webview_attributed {
                let wv_suffix = velt_core::i18n::strings().state.webview2_suffix;
                let text = format_text(
                    &mut self.fmt_buf,
                    format_args!("{}{wv_suffix}", row.webview_host_name),
                );
                (text, None)
            } else {
                row.display_name()
            };

            let show_hover_end = hovered
                && !selected
                && item.lifecycle != LifecycleState::Exited
                && row.pid > 4
                && name_w >= 210.0;
            let hover_end_w = if show_hover_end { 52.0 } else { 0.0 };
            let label_x = icon_r.x + icon_r.w + 8.0;
            #[cfg(feature = "plus")]
            let ppl_label = match ppl_badge {
                Some((prefix, signer, _)) => Some(format_text(
                    &mut self.label_buf,
                    format_args!("{prefix}·{signer}"),
                )),
                None => None,
            };
            #[cfg(feature = "plus")]
            let ppl_w = if ppl_label.is_some() { 66.0 } else { 0.0 };
            #[cfg(not(feature = "plus"))]
            let ppl_w = 0.0_f32;
            let label_w =
                (rr.x + 10.0 + name_w - label_x - 8.0 - inline_icons_w - hover_end_w - ppl_w)
                    .max(20.0);
            #[cfg(feature = "plus")]
            if let (Some(label), Some((_, _, danger))) = (ppl_label, ppl_badge) {
                let col = if danger { t.danger } else { t.amber };
                let br = Rect::new(
                    (rr.x + 10.0 + name_w - inline_icons_w - hover_end_w - ppl_w + 2.0)
                        .max(label_x),
                    rr.y + (rr.h - 16.0) * 0.5,
                    ppl_w - 4.0,
                    16.0,
                );
                let mut bg = col;
                bg.a = 0.12;
                self.painter.fill_rounded_rect(br, 4.0, &bg);
                self.painter.stroke_rounded_rect(br, 4.0, 1.0, &col);
                self.painter
                    .draw_text(label, br, FontStyle::SmallMono, TextAlign::Center, &col);
            }
            let primary_style = if selected {
                FontStyle::BodyMedium
            } else if item.is_group_child {
                FontStyle::Small
            } else {
                FontStyle::Body
            };
            let primary_color = if row.is_suspended {
                t.text_3
            } else if item.is_group_child {
                t.text_2
            } else {
                t.text_1
            };
            let primary_measured = self.painter.measure_text_width(primary, primary_style);
            let secondary_measured =
                secondary_exe.map(|exe| self.painter.measure_text_width(exe, FontStyle::Small));
            let semantic_tag = row.semantic_tag.as_str();
            let cell_layout = if semantic_tag.is_empty() && secondary_exe.is_none() {
                NameCellLayout {
                    primary_rect_w: label_w,
                    tag_rect: None,
                    tag_text_rect: None,
                    secondary_rect: None,
                }
            } else {
                let tag_measured = (!semantic_tag.is_empty()).then(|| {
                    self.painter
                        .measure_text_width(semantic_tag, FontStyle::Small)
                });
                layout_name_cell_segments(
                    label_x,
                    label_w,
                    primary_measured,
                    tag_measured,
                    secondary_measured,
                )
            };
            self.painter.draw_text(
                primary,
                Rect::new(label_x, rr.y, cell_layout.primary_rect_w, rr.h),
                primary_style,
                TextAlign::Left,
                &primary_color,
            );
            if let Some((pill_x, pill_w)) = cell_layout.tag_rect {
                let pill_bg = if t.mode == ThemeMode::Dark {
                    D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.08,
                    }
                } else {
                    D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.055,
                    }
                };
                self.painter.fill_rounded_rect(
                    Rect::new(pill_x.round(), (rr.y + 9.0).round(), pill_w.round(), 18.0),
                    4.0,
                    &pill_bg,
                );
                if let Some((text_x, text_w)) = cell_layout.tag_text_rect {
                    self.painter.draw_text(
                        semantic_tag,
                        Rect::new(text_x, rr.y, text_w, rr.h),
                        FontStyle::Small,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
            }
            let mut inline_x = if let (Some(exe), Some((sec_x, sec_w))) =
                (secondary_exe, cell_layout.secondary_rect)
            {
                let sec_measured = secondary_measured.unwrap_or(0.0);
                self.painter.draw_text(
                    exe,
                    Rect::new(sec_x, rr.y, sec_w, rr.h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
                (sec_x + sec_measured.min(sec_w) + 6.0).round()
            } else if let Some((pill_x, pill_w)) = cell_layout.tag_rect {
                (pill_x + pill_w + 6.0).round()
            } else {
                (label_x + primary_measured.min(cell_layout.primary_rect_w) + 6.0).round()
            };
            // Hover quick action button ("End") on right side of Name cell
            if show_hover_end {
                let end_r = Rect::new(
                    (rr.x + 10.0 + name_w - 48.0).round(),
                    (rr.y + (rr.h - 22.0) * 0.5).round(),
                    42.0,
                    22.0,
                );
                let end_hov = !self.any_overlay_open()
                    && !self.col_menu_open
                    && end_r.contains(self.hover_pos.0, self.hover_pos.1);
                self.painter.fill_rounded_rect(
                    end_r,
                    6.0,
                    &if end_hov {
                        fade_color(t.danger, 0.16)
                    } else {
                        fade_color(t.ink, 0.065)
                    },
                );
                self.painter.draw_text(
                    if velt_core::i18n::is_en() {
                        "End"
                    } else {
                        "结束"
                    },
                    end_r,
                    FontStyle::Small,
                    TextAlign::Center,
                    &if end_hov { t.danger } else { t.text_2 },
                );
                self.push_hit(end_r, UiAction::EndProcessPid(row.pid, row.create_time));
            }
            let max_inline_x =
                (rr.x + 10.0 + name_w - inline_icons_w - hover_end_w - 4.0).max(label_x);
            if inline_x > max_inline_x {
                inline_x = max_inline_x.round();
            }
            let inline_y = (rr.y + (rr.h - 13.0) * 0.5).round();
            if is_watched {
                self.painter.draw_ui_glyph(
                    UiGlyph::Eye,
                    Rect::new(inline_x, inline_y, 13.0, 13.0),
                    t.text_3,
                );
                inline_x += 17.0;
            }
            if anomaly_count > 0 {
                let key = velt_core::ProcessKey::new(row.pid, row.create_time);
                let affected = |a: &&velt_state::Anomaly| {
                    a.key == key
                        || (aggregate
                            && state.latest.as_ref().is_some_and(|s| {
                                s.processes.iter().any(|p| {
                                    velt_core::ProcessKey::from(p) == a.key
                                        && p.name.eq_ignore_ascii_case(&row.name)
                                })
                            }))
                };
                let worst = state
                    .leak_alerts()
                    .iter()
                    .filter(affected)
                    .max_by_key(|a| a.kind.severity());
                let color = if worst.is_some_and(|a| a.kind.severity() >= 2) {
                    t.danger
                } else {
                    t.amber
                };
                let warn_r = Rect::new(inline_x, inline_y, 13.0, 13.0);
                self.painter.draw_ui_glyph(UiGlyph::Warning, warn_r, color);
                if !self.any_overlay_open()
                    && Rect::new(warn_r.x - 3.0, rr.y, 19.0, rr.h)
                        .contains(self.hover_pos.0, self.hover_pos.1)
                {
                    let total = state.leak_alerts().iter().filter(affected).count();
                    if let Some(worst) = worst {
                        let _ = write!(
                            self.anomaly_hover_text,
                            "{anomaly_count}{}{}{}{total}{}",
                            sp.anomaly_group_procs_mid,
                            worst.kind.label(),
                            sp.anomaly_group_total_mid,
                            sp.anomaly_group_total_suffix
                        );
                    }
                }
            }

            let mut vx = rr.x + 10.0 + name_w;
            let pid_txt = if aggregate {
                "—"
            } else {
                format_text(&mut self.fmt_buf, format_args!("{}", row.pid))
            };
            self.painter.draw_text(
                pid_txt,
                Rect::new(vx, rr.y, pid_w, rr.h),
                FontStyle::Mono,
                TextAlign::Center,
                &t.text_3,
            );
            vx += pid_w;
            if self.show_col_status {
                let status_style = if item.is_group_child {
                    FontStyle::Small
                } else {
                    FontStyle::Body
                };
                if row.is_hung {
                    self.painter.draw_text(
                        sp.status_hung,
                        Rect::new(vx, rr.y, status_w, rr.h),
                        status_style,
                        TextAlign::Center,
                        &t.danger,
                    );
                } else if row.is_suspended {
                    self.painter.draw_text(
                        sp.status_suspended,
                        Rect::new(vx, rr.y, status_w, rr.h),
                        status_style,
                        TextAlign::Center,
                        &t.amber,
                    );
                } else if row.is_efficiency_mode {
                    let content_w = 46.0_f32.min((status_w - 4.0).max(24.0));
                    let content_x = (vx + (status_w - content_w) * 0.5).round();
                    self.painter.draw_ui_glyph(
                        UiGlyph::Leaf,
                        Rect::new(content_x, (rr.y + (rr.h - 11.0) * 0.5).round(), 11.0, 11.0),
                        t.success,
                    );
                    self.painter.draw_text(
                        sp.status_eco,
                        Rect::new(content_x + 13.0, rr.y, (content_w - 13.0).max(12.0), rr.h),
                        status_style,
                        TextAlign::Left,
                        &t.success,
                    );
                } else {
                    self.painter.draw_text(
                        sp.status_running,
                        Rect::new(vx, rr.y, status_w, rr.h),
                        status_style,
                        TextAlign::Center,
                        &t.text_3,
                    );
                }
                vx += status_w;
            }
            let row_rates_pending = state.latest.as_ref().is_some_and(|s| {
                s.summary.telemetry_pending
                    || if item.has_children {
                        row.all_members_pending
                    } else {
                        s.summary
                            .pid_rates_pending
                            .contains(&velt_core::ProcessKey::new(row.pid, row.create_time))
                    }
            });
            let cpu_quiet = !row_rates_pending && row.cpu_percent < 0.05;
            let cpu_txt = if row_rates_pending {
                sperf.pending_sample
            } else if cpu_quiet {
                "–"
            } else {
                format_text(
                    &mut self.fmt_buf,
                    format_args!("{:.1}%", Fixed::new(row.cpu_percent)),
                )
            };
            let cpu_col = if row_rates_pending || cpu_quiet {
                t.text_3
            } else if offset_i == pk_cpu.0 {
                t.accent
            } else {
                ink_load((row.cpu_percent / 18.0).clamp(0.15, 1.0))
            };
            self.painter.draw_text(
                cpu_txt,
                Rect::new(vx, rr.y, cpu_w, rr.h),
                FontStyle::Mono,
                TextAlign::Center,
                &cpu_col,
            );
            vx += cpu_w;
            if self.show_col_gpu {
                let gpu_quiet = row.gpu_percent < 0.1;
                let gpu_txt = row
                    .gpu_status
                    .format_percent(&mut self.fmt_buf, row.gpu_percent);
                let gpu_col = if gpu_quiet {
                    t.text_3
                } else if offset_i == pk_gpu.0 {
                    t.accent
                } else {
                    ink_load((row.gpu_percent / 20.0).clamp(0.15, 1.0))
                };
                self.painter.draw_text(
                    gpu_txt,
                    Rect::new(vx, rr.y, gpu_w, rr.h),
                    FontStyle::Mono,
                    TextAlign::Center,
                    &gpu_col,
                );
                vx += gpu_w;
            }
            let mem_col = if offset_i == pk_mem.0 {
                t.accent
            } else {
                let mem_mb = row.memory_bytes as f32 / (1024.0 * 1024.0);
                ink_load((mem_mb / 1200.0).clamp(0.12, 1.0))
            };
            self.painter.draw_text(
                format_mem_unit_into(&mut self.fmt_buf, row.memory_bytes, self.byte_unit),
                Rect::new(vx, rr.y, mem_w, rr.h),
                FontStyle::Mono,
                TextAlign::Center,
                &mem_col,
            );
            vx += mem_w;
            if self.show_col_disk {
                let dsk_quiet = row.disk_bytes_per_sec == 0;
                let dsk_txt = if row.io_pending {
                    sperf.pending_sample
                } else {
                    format_rate_unit_into(&mut self.fmt_buf, row.disk_bytes_per_sec, self.byte_unit)
                };
                let dsk_col = if row.io_pending || dsk_quiet {
                    t.text_3
                } else if offset_i == pk_dsk.0 {
                    t.accent
                } else {
                    let mb_s = row.disk_bytes_per_sec as f32 / (1024.0 * 1024.0);
                    ink_load((mb_s / 8.0).clamp(0.18, 1.0))
                };
                self.painter.draw_text(
                    dsk_txt,
                    Rect::new(vx, rr.y, disk_w, rr.h),
                    FontStyle::Mono,
                    TextAlign::Center,
                    &dsk_col,
                );
                vx += disk_w;
            }
            if self.show_col_net {
                let net_txt =
                    row.net_status
                        .format_rate(&mut self.fmt_buf, row.net_bps, self.byte_unit);
                let net_col = if !row.net_status.measured() || row.net_bps == 0 {
                    t.text_3
                } else if offset_i == pk_net.0 {
                    t.accent
                } else {
                    let mb_s = row.net_bps as f32 / (1024.0 * 1024.0);
                    ink_load((mb_s / 4.0).clamp(0.18, 1.0))
                };
                self.painter.draw_text(
                    net_txt,
                    Rect::new(vx, rr.y, net_w, rr.h),
                    FontStyle::Mono,
                    TextAlign::Center,
                    &net_col,
                );
                vx += net_w;
            }
            if self.show_col_threads {
                let th_txt = format_text(
                    &mut self.fmt_buf,
                    format_args!("{} / {}", row.threads, row.handles),
                );
                self.painter.draw_text(
                    th_txt,
                    Rect::new(vx, rr.y, (thr_w - 10.0).max(16.0), rr.h),
                    FontStyle::Mono,
                    TextAlign::Right,
                    &t.text_3,
                );
                vx += thr_w;
            }
            if is_pro {
                let (port_txt, port_color) = if let Some(p) = row.primary_port {
                    (
                        format_text(&mut self.fmt_buf, format_args!(":{p}")),
                        t.text_1,
                    )
                } else {
                    ("—", t.text_3)
                };
                self.painter.draw_text(
                    port_txt,
                    Rect::new(vx, rr.y, port_w, rr.h),
                    FontStyle::Mono,
                    TextAlign::Center,
                    &port_color,
                );
                vx += port_w;
            }
            if self.proc_extra_cols != 0 {
                self.draw_extra_proc_cells(row, vx, rr);
            }

            if item.lifecycle == LifecycleState::Exited {
                continue;
            }
            let dbl_action = if item.has_children {
                if is_pro && state.tree_view {
                    DoubleClickAction::ToggleTreeNode(row.pid)
                } else {
                    DoubleClickAction::ToggleExpandGroup(row.pid)
                }
            } else {
                DoubleClickAction::OpenProInspectorInstance(row.pid, row.create_time)
            };
            self.dbl_regions.push(DoubleClickRegion {
                rect: rr,
                action: dbl_action,
            });
            if identity.is_none() {
                continue;
            }
            let title_start = self.context_titles.len();
            let _ = write!(self.context_titles, "{} · PID {}", row.name, row.pid);
            self.rclick_regions.push(RClickRegion {
                rect: rr,
                title: title_start..self.context_titles.len(),
                target: ContextTarget::Process {
                    pid: row.pid,
                    create_time: row.create_time,
                    has_children: item.has_children,
                    is_expanded: item.is_expanded,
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
            if let Some(checkpoint) = checkpoint {
                self.discard_table_hits(checkpoint);
            }
        }
        drop(rows);
        self.proc_expand_anim = disclosure;
        drop(_clip);
        self.clip_regions_since(
            hit_start,
            dbl_start,
            rclick_start,
            self.list_scroll.viewport,
        );
        self.process_motion.end();
        self.process_hscroll.draw(&self.painter, t);
    }

    fn draw_extra_proc_cells(&mut self, row: &ProcessRow, mut vx: f32, rr: Rect) {
        let t = self.theme;
        let now_secs = now_unix_secs();
        for spec in EXTRA_PROC_COLS {
            if (self.proc_extra_cols & spec.bit) == 0 {
                continue;
            }
            let cell_r = Rect::new(vx + 4.0, rr.y, (spec.width - 8.0).max(16.0), rr.h);
            let style = if spec.mono {
                FontStyle::SmallMono
            } else {
                FontStyle::Small
            };
            let mut color = t.text_3;
            let text: &str = match spec.bit {
                velt_core::EXTRA_COL_RUNTIME => {
                    if row.create_time <= 0 {
                        "—"
                    } else {
                        const EPOCH_DIFF_SECS: u64 = 11_644_473_600;
                        let start_unix =
                            (row.create_time as u64 / 10_000_000).saturating_sub(EPOCH_DIFF_SECS);
                        let secs = now_secs.saturating_sub(start_unix);
                        let d = secs / 86_400;
                        let h = (secs % 86_400) / 3600;
                        let m = (secs % 3600) / 60;
                        let s = secs % 60;
                        if d > 0 {
                            format_text(&mut self.fmt_buf, format_args!("{d}d {h}h"))
                        } else if h > 0 {
                            format_text(&mut self.fmt_buf, format_args!("{h}h {m}m"))
                        } else if m > 0 {
                            format_text(&mut self.fmt_buf, format_args!("{m}m {s}s"))
                        } else {
                            format_text(&mut self.fmt_buf, format_args!("{s}s"))
                        }
                    }
                }
                velt_core::EXTRA_COL_KERNEL_USER_CPU => format_text(
                    &mut self.fmt_buf,
                    format_args!(
                        "{:.1}%/{:.1}%",
                        Fixed::new(row.kernel_percent),
                        Fixed::new(row.user_percent)
                    ),
                ),
                velt_core::EXTRA_COL_CONTEXT_SWITCHES => {
                    if row.context_switches >= 1_000_000 {
                        format_text(
                            &mut self.fmt_buf,
                            format_args!(
                                "{:.1}M",
                                Fixed::new(row.context_switches as f64 / 1_000_000.0)
                            ),
                        )
                    } else if row.context_switches >= 1_000 {
                        format_text(
                            &mut self.fmt_buf,
                            format_args!(
                                "{:.1}K",
                                Fixed::new(row.context_switches as f64 / 1_000.0)
                            ),
                        )
                    } else {
                        format_text(&mut self.fmt_buf, format_args!("{}", row.context_switches))
                    }
                }
                velt_core::EXTRA_COL_HARD_FAULTS => {
                    format_text(&mut self.fmt_buf, format_args!("{}", row.hard_faults))
                }
                velt_core::EXTRA_COL_PAGED_POOL => {
                    if row.paged_pool_bytes == 0 {
                        "—"
                    } else {
                        format_mem_unit_into(
                            &mut self.fmt_buf,
                            row.paged_pool_bytes,
                            self.byte_unit,
                        )
                    }
                }
                velt_core::EXTRA_COL_NON_PAGED_POOL => {
                    if row.non_paged_pool_bytes == 0 {
                        "—"
                    } else {
                        format_mem_unit_into(
                            &mut self.fmt_buf,
                            row.non_paged_pool_bytes,
                            self.byte_unit,
                        )
                    }
                }
                velt_core::EXTRA_COL_GPU_DEDICATED => {
                    if row.gpu_dedicated_bytes == 0 {
                        "—"
                    } else {
                        color = t.text_2;
                        format_mem_unit_into(
                            &mut self.fmt_buf,
                            row.gpu_dedicated_bytes,
                            self.byte_unit,
                        )
                    }
                }
                velt_core::EXTRA_COL_GPU_SHARED => {
                    if row.gpu_shared_bytes == 0 {
                        "—"
                    } else {
                        format_mem_unit_into(
                            &mut self.fmt_buf,
                            row.gpu_shared_bytes,
                            self.byte_unit,
                        )
                    }
                }
                velt_core::EXTRA_COL_COMMAND_LINE => {
                    if row.command_line.is_empty() {
                        "—"
                    } else {
                        color = t.text_2;
                        &row.command_line
                    }
                }
                velt_core::EXTRA_COL_ARCH => {
                    if row.arch.is_empty() {
                        "—"
                    } else {
                        &row.arch
                    }
                }
                velt_core::EXTRA_COL_ELEVATED => {
                    let sp = &velt_core::i18n::strings().ui_processes;
                    if row.integrity.is_empty() {
                        "—"
                    } else if row.is_elevated() {
                        color = t.text_1;
                        sp.yes
                    } else {
                        sp.no
                    }
                }
                velt_core::EXTRA_COL_FILE_VERSION => {
                    if row.file_version.is_empty() {
                        "—"
                    } else {
                        &row.file_version
                    }
                }
                velt_core::EXTRA_COL_POWER_USAGE => {
                    let (label, lvl) = row.power_usage_level();
                    if lvl >= 3 {
                        color = t.amber;
                    } else if lvl >= 2 {
                        color = t.text_1;
                    }
                    label
                }
                _ => "—",
            };
            self.painter
                .draw_text(text, cell_r, style, spec.align, &color);
            vx += spec.width;
        }
    }

    #[inline(never)]
    pub(crate) fn draw_col_menu(&mut self, state: &AppState) {
        let t = self.theme;
        let sp = &velt_core::i18n::strings().ui_processes;
        let cols_r = self.col_menu_anchor;
        self.push_hit(
            Rect::new(0.0, 0.0, self.width, self.height),
            UiAction::ToggleColMenu,
        );
        let pop_w = 186.0;
        let show_mode = self.uses_left_nav();
        let shift = if show_mode { 30.0 } else { 0.0 };
        let pop_h = 358.0 + shift;
        let pop_x =
            (cols_r.x + cols_r.w - pop_w).clamp(12.0, (self.width - pop_w - 12.0).max(12.0));
        let pop_y = (cols_r.y + cols_r.h + 4.0)
            .min(self.height - pop_h - 8.0)
            .max(8.0);
        let pop_r = Rect::new(pop_x, pop_y, pop_w, pop_h);
        self.painter.draw_shadow_rounded_rect(pop_r, 9.0, 0.85);
        widgets::draw_card_frame(&self.painter, pop_r, 9.0, t.surface, t.border_strong);
        self.push_hit(pop_r, UiAction::None);

        let tree_ir = Rect::new(pop_r.x + 6.0, pop_r.y + 6.0, pop_w - 12.0, 28.0);
        if tree_ir.contains(self.hover_pos.0, self.hover_pos.1) {
            self.painter.fill_rounded_rect(tree_ir, 6.0, &t.hover);
        }
        self.painter.draw_text(
            if state.tree_view { "✓" } else { "" },
            Rect::new(tree_ir.x + 6.0, tree_ir.y, 16.0, tree_ir.h),
            FontStyle::Small,
            TextAlign::Center,
            &t.accent,
        );
        self.painter.draw_text(
            sp.menu_tree_view,
            Rect::new(tree_ir.x + 24.0, tree_ir.y, tree_ir.w - 28.0, tree_ir.h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_1,
        );
        self.push_hit(tree_ir, UiAction::ToggleTreeView);

        if show_mode {
            let ir = Rect::new(tree_ir.x, tree_ir.y + 30.0, tree_ir.w, tree_ir.h);
            if ir.contains(self.hover_pos.0, self.hover_pos.1) {
                self.painter.fill_rounded_rect(ir, 6.0, &t.hover);
            }
            let grouped = state.mode == ViewMode::Normal;
            let en = velt_core::i18n::current_lang() == velt_core::i18n::ResolvedLang::EnUs;
            self.painter.draw_text(
                match (grouped, en) {
                    (true, true) => "Show each process",
                    (true, false) => "显示单个进程",
                    (false, true) => "Group by app",
                    (false, false) => "按应用分组",
                },
                Rect::new(ir.x + 24.0, ir.y, ir.w - 28.0, ir.h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_1,
            );
            self.push_hit(
                ir,
                UiAction::SetMode(if grouped {
                    ViewMode::Pro
                } else {
                    ViewMode::Normal
                }),
            );
        }

        let sep_y = (pop_r.y + 39.0 + shift).round() + 0.5;
        self.painter.draw_line(
            pop_r.x + 10.0,
            sep_y,
            pop_r.x + pop_w - 10.0,
            sep_y,
            1.0,
            &t.border,
        );

        let col_items = [
            (0usize, sp.menu_col_status, self.show_col_status),
            (1, "GPU %", self.show_col_gpu),
            (2, sp.menu_col_disk, self.show_col_disk),
            (3, sp.menu_col_net, self.show_col_net),
            (4, sp.menu_col_threads, self.show_col_threads),
        ];
        for (idx, lbl, on) in col_items {
            let ir = Rect::new(
                pop_r.x + 6.0,
                pop_r.y + 44.0 + shift + idx as f32 * 30.0,
                pop_w - 12.0,
                28.0,
            );
            let hov = ir.contains(self.hover_pos.0, self.hover_pos.1);
            if hov {
                self.painter.fill_rounded_rect(ir, 6.0, &t.hover);
            }
            self.painter.draw_text(
                if on { "✓" } else { "" },
                Rect::new(ir.x + 6.0, ir.y, 16.0, ir.h),
                FontStyle::Small,
                TextAlign::Center,
                &t.accent,
            );
            self.painter.draw_text(
                lbl,
                Rect::new(ir.x + 24.0, ir.y, ir.w - 28.0, ir.h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_1,
            );
            self.push_hit(ir, UiAction::ToggleProcCol(idx));
        }

        let sep2_y = (pop_r.y + 198.0 + shift).round() + 0.5;
        self.painter.draw_line(
            pop_r.x + 10.0,
            sep2_y,
            pop_r.x + pop_w - 10.0,
            sep2_y,
            1.0,
            &t.border,
        );
        let ops = [
            (0usize, sp.menu_run_new_task, UiAction::OpenRunModal),
            (
                1,
                sp.menu_restart_explorer,
                UiAction::RequestRestartExplorer,
            ),
            (
                2,
                sp.menu_export_csv,
                UiAction::ExportCsv(ActiveTab::Processes),
            ),
            (
                3,
                if self.proc_leak_filter {
                    sp.menu_only_anomalies_checked
                } else {
                    sp.menu_only_anomalies
                },
                UiAction::ToggleLeakFilter,
            ),
            (4, sp.menu_more_columns, UiAction::OpenColPicker),
        ];
        for (idx, lbl, action) in ops {
            let ir = Rect::new(
                pop_r.x + 6.0,
                pop_r.y + 204.0 + shift + idx as f32 * 30.0,
                pop_w - 12.0,
                28.0,
            );
            if ir.contains(self.hover_pos.0, self.hover_pos.1) {
                self.painter.fill_rounded_rect(ir, 6.0, &t.hover);
            }
            self.painter.draw_text(
                lbl,
                Rect::new(ir.x + 10.0, ir.y, ir.w - 16.0, ir.h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_1,
            );
            self.push_hit(ir, action);
        }
    }

    #[inline(never)]
    pub(crate) fn draw_pro_drawer(&mut self, r: Rect, state: &AppState, items: &[ProcessListItem]) {
        let t = self.theme;
        self.drawer_panel_rect = r;
        // Use a neutral shadow: ink is white in dark mode.
        for i in 0..14 {
            let alpha = if t.mode == ThemeMode::Dark {
                0.20
            } else {
                0.06
            };
            self.painter.fill_rect(
                Rect::new(r.x - i as f32 - 1.0, r.y, 1.0, r.h),
                &D2D1_COLOR_F {
                    a: alpha * (1.0 - i as f32 / 14.0).powi(2),
                    ..Default::default()
                },
            );
        }
        self.painter.fill_rect(r, &t.surface);
        let div_x = r.x.round() + 0.5;
        self.painter
            .draw_line(div_x, r.y, div_x, r.y + r.h, 1.0, &fade_color(t.ink, 0.09));

        let close_r = Rect::new(r.x + r.w - 14.0 - 24.0, r.y + 12.0, 24.0, 24.0);
        let close_hovered = !self.any_overlay_open()
            && !self.col_menu_open
            && close_r.contains(self.hover_pos.0, self.hover_pos.1);
        if close_hovered {
            self.painter.fill_rounded_rect(
                close_r,
                6.0,
                &if self.mouse_down { t.selected } else { t.hover },
            );
        }
        self.painter.draw_text(
            "×",
            close_r,
            FontStyle::BodyMedium,
            TextAlign::Center,
            &if close_hovered { t.text_1 } else { t.text_3 },
        );
        self.push_hit(close_r, UiAction::CloseDrawer);

        let key = (state.view_rev, state.selected_process);
        if self.selected_row_key != Some(key) {
            self.selected_row_index = state.selected_process.and_then(|identity| {
                items
                    .iter()
                    .position(|i| i.focus_key(state.mode) == Some(identity))
            });
            self.selected_row_key = Some(key);
        }
        let selected_row = self
            .selected_row_index
            .and_then(|i| items.get(i))
            .map(|i| &i.row);

        let sp = &velt_core::i18n::strings().ui_processes;
        let Some(row) = selected_row else {
            self.painter.draw_text(
                sp.inspector_empty,
                r,
                FontStyle::Small,
                TextAlign::Center,
                &t.text_3,
            );
            return;
        };

        let wave_h = if r.h >= 360.0 { 48.0 } else { 0.0 };
        let header_extra = if cfg!(feature = "plus") { 24.0 } else { 0.0 };
        let top_h = 140.0 + wave_h + header_extra;
        let px = r.x + 18.0;
        let pw = r.w - 36.0;

        let icon_box = Rect::new(px, r.y + 14.0, 30.0, 30.0);
        let icon_r = Rect::new(icon_box.x + 4.0, icon_box.y + 4.0, 22.0, 22.0);
        self.draw_process_icon(row.icon_exe_path(), icon_r);

        let is_watched =
            state
                .process_watch
                .is_watching_instance(&row.exe_path, row.pid, row.create_time);
        let watch_r = Rect::new(close_r.x - 28.0, close_r.y, 24.0, 24.0);
        let watch_hov =
            !self.any_overlay_open() && watch_r.contains(self.hover_pos.0, self.hover_pos.1);
        if is_watched || watch_hov {
            self.painter.fill_rounded_rect(
                watch_r,
                6.0,
                &fade_color(t.ink, if is_watched { 0.10 } else { 0.06 }),
            );
        }
        self.painter.draw_ui_glyph(
            UiGlyph::Eye,
            Rect::new(watch_r.x + 5.0, watch_r.y + 5.0, 14.0, 14.0),
            if is_watched {
                t.accent
            } else if watch_hov {
                t.text_1
            } else {
                t.text_3
            },
        );
        self.push_hit(
            watch_r,
            UiAction::ToggleWatchProcessPid(row.pid, row.create_time),
        );

        let title_x = icon_box.x + icon_box.w + 10.0;
        let title_w = (watch_r.x - title_x - 6.0).max(60.0);
        let title_str = if !row.desc.is_empty() {
            row.desc.as_ref()
        } else if !row.window_title.is_empty() {
            row.window_title.as_str()
        } else {
            row.name.as_str()
        };
        self.painter.draw_text(
            title_str,
            Rect::new(title_x, r.y + 11.0, title_w, 20.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        let sub_meta = format_text(
            &mut self.fmt_buf,
            format_args!("PID {} · {}", row.pid, row.name),
        );
        self.painter.draw_text(
            sub_meta,
            Rect::new(title_x, r.y + 30.0, title_w, 16.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_3,
        );
        #[cfg(feature = "plus")]
        {
            // Protection micro-badge (PPL / WinTcb) for the inspected instance.
            if let Some((prefix, signer, danger)) = self
                .process_protection(row.pid, row.create_time)
                .and_then(|prot| crate::plus::pages::protection_badge(&prot))
            {
                let label = format_text(&mut self.fmt_buf, format_args!("{prefix}·{signer}"));
                let bw = (self.painter.measure_text_width(label, FontStyle::SmallMono) + 14.0)
                    .clamp(48.0, 112.0);
                let br = Rect::new(px, r.y + 51.0, bw, 18.0);
                let col = if danger { t.danger } else { t.amber };
                let mut bg = col;
                bg.a = 0.12;
                self.painter.fill_rounded_rect(br, 4.0, &bg);
                self.painter.stroke_rounded_rect(br, 4.0, 1.0, &col);
                self.painter
                    .draw_text(label, br, FontStyle::SmallMono, TextAlign::Center, &col);
            }
            // Quick entry to configure a "notify me when this process exits" rule.
            let label = if velt_core::i18n::is_en() {
                "Notify on exit"
            } else {
                "完成后通知"
            };
            let notify_w = self
                .painter
                .measure_text_width(label, FontStyle::Small)
                .ceil()
                + 16.0;
            let notify_r = Rect::new(px + pw - notify_w, r.y + 49.0, notify_w, 22.0);
            let nhov =
                !self.any_overlay_open() && notify_r.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter
                .fill_rounded_rect(notify_r, 5.0, &if nhov { t.hover } else { t.subtle });
            self.painter.draw_text(
                label,
                notify_r,
                FontStyle::Small,
                TextAlign::Center,
                &t.text_1,
            );
            self.push_hit(notify_r, UiAction::PlusNotifyWhenDone);
        }

        let active_hero = self.hero_metric_idx.min(4);
        if wave_h > 0.0
            && let Some(snapshot) = &state.latest
        {
            let value = match active_hero {
                0 => row.cpu_percent,
                1 => row.memory_bytes as f32,
                2 => row.gpu_percent,
                3 => row.disk_bytes_per_sec as f32,
                _ => row.net_bps as f32,
            };
            let trend = &mut self.inspector_trend;
            trend.set_io_source(if active_hero == 3 {
                row.io_source
            } else {
                Default::default()
            });
            if active_hero == 4 && trend.net_source != row.net_source {
                trend.key = None;
                trend.net_source = row.net_source;
            }
            if (active_hero == 2 && row.gpu_status != velt_core::RateStatus::Ready)
                || (active_hero == 3 && row.io_pending)
                || (active_hero == 4 && row.net_status != velt_core::RateStatus::Ready)
            {
                trend.key = None;
                trend.samples = Default::default();
            } else {
                trend.observe(
                    (row.pid, row.create_time, state.mode, active_hero),
                    snapshot.timestamp_ms,
                    value,
                );
                let mut wave_buf = [0.0; 60];
                let values = trend.samples.copy_values(&mut wave_buf);
                let max = (values.iter().copied().fold(0.0_f32, f32::max) * 1.15).max(1.0);
                let wave = Rect::new(px, r.y + 56.0 + header_extra, pw, 38.0);
                self.painter.draw_line(
                    px,
                    wave.y + wave.h,
                    px + pw,
                    wave.y + wave.h,
                    1.0,
                    &t.border,
                );
                self.painter
                    .draw_sparkline(wave, values, max, 1.4, t.text_1);
                self.painter.fill_circle(
                    px + pw,
                    wave.y + wave.h * (1.0 - value / max),
                    2.5,
                    &t.accent,
                );
            }
        }
        let strip_y = r.y + 54.0 + wave_h + header_extra;
        let strip_h = 38.0;
        let cell_w = pw / 5.0;
        let m_labels = [
            "CPU",
            sp.kpi_memory,
            "GPU",
            row.io_source.label(),
            row.net_source.label(),
        ];
        for (i, label) in m_labels.iter().enumerate() {
            let mr = Rect::new(px + i as f32 * cell_w, strip_y, cell_w - 2.0, strip_h);
            let on = i == active_hero;
            let mhov = !self.any_overlay_open() && mr.contains(self.hover_pos.0, self.hover_pos.1);
            if mhov {
                self.painter
                    .fill_rounded_rect(mr, 6.0, &fade_color(t.ink, 0.045));
            }
            let mut val_str = match i {
                0 => format_text(
                    &mut self.fmt_buf,
                    format_args!("{:.1}%", Fixed::new(row.cpu_percent)),
                ),
                1 => format_mem_unit_into(&mut self.fmt_buf, row.memory_bytes, self.byte_unit),
                2 => row
                    .gpu_status
                    .format_percent(&mut self.fmt_buf, row.gpu_percent),
                3 => {
                    if !row.io_pending {
                        format_rate_unit_into(
                            &mut self.fmt_buf,
                            row.disk_bytes_per_sec,
                            self.byte_unit,
                        )
                    } else {
                        "–"
                    }
                }
                _ => row
                    .net_status
                    .format_rate(&mut self.fmt_buf, row.net_bps, self.byte_unit),
            };
            let value_w = (mr.w - 4.0).max(16.0);
            let mut style = if on {
                FontStyle::BodyMedium
            } else {
                FontStyle::SmallMono
            };
            if self.painter.measure_text_width(val_str, style) > value_w {
                style = FontStyle::Small;
            }
            if ((i == 3 && !row.io_pending)
                || (i == 4 && row.net_status == velt_core::RateStatus::Ready))
                && self.painter.measure_text_width(val_str, style) > value_w
            {
                let rate = if i == 3 {
                    row.disk_bytes_per_sec
                } else {
                    row.net_bps
                };
                let base = self.byte_unit.base();
                let units = self.byte_unit.rate_units();
                let unit = (1..units.len())
                    .rev()
                    .find(|&n| rate as f64 >= base.powi(n as i32))
                    .unwrap_or(0);
                let value = rate as f64 / base.powi(unit as i32);
                val_str = format_text(
                    &mut self.fmt_buf,
                    format_args!("{:.1} {}", Fixed::new(value), units[unit]),
                );
                if self.painter.measure_text_width(val_str, style) > value_w {
                    val_str = format_text(
                        &mut self.fmt_buf,
                        format_args!("{:.0} {}", Fixed::new(value), units[unit]),
                    );
                }
            }
            self.painter.draw_text(
                val_str,
                Rect::new(mr.x + 2.0, mr.y + 3.0, value_w, 18.0),
                style,
                TextAlign::Left,
                &if on { t.text_1 } else { t.text_3 },
            );
            self.painter.draw_text(
                label,
                Rect::new(mr.x + 2.0, mr.y + 21.0, (mr.w - 4.0).max(16.0), 14.0),
                FontStyle::Small,
                TextAlign::Left,
                &if on { t.text_1 } else { t.text_3 },
            );
            self.push_hit(mr, UiAction::SelectHeroMetric(i));
        }

        // Action row matching Inspector.tsx: wide soft-fill "End process tree" + 3 clean icon buttons (Eco, Suspend, Trim)
        let act_y = strip_y + 46.0;
        let icon_btn_w = 30.0;
        let icon_gap = 6.0;
        let end_w = (pw - icon_btn_w * 3.0 - icon_gap * 3.0).max(96.0);
        let end_r = Rect::new(px, act_y, end_w, 30.0);
        let end_hov =
            !self.any_overlay_open() && end_r.contains(self.hover_pos.0, self.hover_pos.1);
        self.painter.fill_rounded_rect(
            end_r,
            8.0,
            &if end_hov {
                fade_color(t.danger, 0.14)
            } else {
                fade_color(
                    t.ink,
                    if t.mode == ThemeMode::Dark {
                        0.08
                    } else {
                        0.055
                    },
                )
            },
        );
        self.painter.draw_text(
            sp.btn_end_tree,
            end_r,
            FontStyle::Small,
            TextAlign::Center,
            &if end_hov { t.danger } else { t.text_1 },
        );
        self.push_hit(end_r, UiAction::EndTreeSelected);

        let b_eco = Rect::new(end_r.x + end_r.w + icon_gap, act_y, icon_btn_w, 30.0);
        let b_susp = Rect::new(b_eco.x + icon_btn_w + icon_gap, act_y, icon_btn_w, 30.0);
        let b_trim = Rect::new(b_susp.x + icon_btn_w + icon_gap, act_y, icon_btn_w, 30.0);
        for (br, glyph, active, action) in [
            (
                b_eco,
                UiGlyph::Leaf,
                row.is_efficiency_mode,
                UiAction::SetEfficiencyModePid(row.pid, row.create_time, !row.is_efficiency_mode),
            ),
            (
                b_susp,
                if row.is_suspended {
                    UiGlyph::Play
                } else {
                    UiGlyph::Pause
                },
                row.is_suspended,
                UiAction::ToggleSuspendSelected,
            ),
            (
                b_trim,
                UiGlyph::Scissors,
                false,
                UiAction::EmptyWorkingSetPid(row.pid, row.create_time),
            ),
        ] {
            let bhov = !self.any_overlay_open() && br.contains(self.hover_pos.0, self.hover_pos.1);
            if active || bhov {
                self.painter.fill_rounded_rect(
                    br,
                    8.0,
                    &fade_color(t.ink, if active { 0.10 } else { 0.06 }),
                );
            }
            self.painter.draw_ui_glyph(
                glyph,
                Rect::new(br.x + 8.0, br.y + 8.0, 14.0, 14.0),
                if active {
                    t.accent
                } else if bhov {
                    t.text_1
                } else {
                    t.text_2
                },
            );
            self.push_hit(br, action);
        }

        let tabs_y = (r.y + top_h).round() + 0.5;
        self.painter
            .draw_line(r.x, tabs_y, r.x + r.w, tabs_y, 1.0, &t.border);

        let tabs_h = 34.0;
        let drawer_tab_count = if cfg!(feature = "plus") {
            5usize
        } else {
            4usize
        };
        let tab_w = (r.w - 24.0) / drawer_tab_count as f32;
        let is_en = velt_core::i18n::is_en();
        let mod_label = if self.selected_modules.is_empty() {
            sp.tab_modules
        } else {
            format_text(
                &mut self.fmt_buf,
                format_args!("{} ({})", sp.tab_modules, self.selected_modules.len()),
            )
        };
        let mut drawer_tabs = [widgets::UnderlineTabItem {
            label: sp.tab_overview,
            width: tab_w,
            active: false,
        }; 5];
        drawer_tabs[0] = widgets::UnderlineTabItem {
            label: sp.tab_overview,
            width: tab_w,
            active: state.drawer_tab == DrawerTab::Overview,
        };
        drawer_tabs[1] = widgets::UnderlineTabItem {
            label: if is_en { "Sched" } else { "调度" },
            width: tab_w,
            active: state.drawer_tab == DrawerTab::Scheduling,
        };
        drawer_tabs[2] = widgets::UnderlineTabItem {
            label: mod_label,
            width: tab_w,
            active: state.drawer_tab == DrawerTab::Modules,
        };
        drawer_tabs[3] = widgets::UnderlineTabItem {
            label: if is_en && tab_w < 124.0 {
                "Threads"
            } else {
                sp.tab_threads_handles
            },
            width: tab_w,
            active: state.drawer_tab == DrawerTab::ThreadsHandles,
        };
        #[cfg(feature = "plus")]
        {
            drawer_tabs[4] = widgets::UnderlineTabItem {
                label: if is_en { "Privileges" } else { "特权" },
                width: tab_w,
                active: state.drawer_tab == DrawerTab::Privileges,
            };
        }
        widgets::draw_underline_tabs(
            &self.painter,
            &t,
            self.hover_pos,
            false,
            &mut self.hit_regions,
            r.x + 12.0,
            tabs_y,
            tabs_h,
            widgets::UnderlineTabsStyle {
                gap: 0.0,
                hover_radius: 0.0,
                active_font: FontStyle::Small,
                inactive_font: FontStyle::Small,
                hover_brighten: false,
                inactive_muted: true,
            },
            &drawer_tabs[..drawer_tab_count],
            &mut |i| {
                Some(UiAction::SetDrawerTab(match i {
                    0 => DrawerTab::Overview,
                    1 => DrawerTab::Scheduling,
                    2 => DrawerTab::Modules,
                    3 => DrawerTab::ThreadsHandles,
                    _ => DrawerTab::Privileges,
                }))
            },
        );
        // Sliding drawer tab indicator
        let ind_x = r.x + 12.0 + self.dtab_indicator_x * tab_w + 6.0;
        let ind_y = (tabs_y + tabs_h - 1.5).round();
        self.painter
            .draw_line(ind_x, ind_y, ind_x + tab_w - 12.0, ind_y, 2.0, &t.ink);

        let body_y = (tabs_y + tabs_h).round() + 0.5;
        self.painter
            .draw_line(r.x, body_y, r.x + r.w, body_y, 1.0, &t.border);

        let body_r = Rect::new(
            px,
            body_y + 12.0,
            (r.w - 22.0).max(100.0),
            (r.y + r.h - body_y - 16.0).max(1.0),
        );
        if self.detail_loading {
            self.painter.draw_text(
                sp.inspector_loading,
                body_r,
                FontStyle::Small,
                TextAlign::Center,
                &t.text_3,
            );
            return;
        }
        let mut body_r = body_r;
        if let Some(message) = self.detail_notice {
            self.painter.draw_text(
                message,
                Rect::new(body_r.x, body_r.y, body_r.w, 22.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.amber,
            );
            body_r.y += 24.0;
            body_r.h = (body_r.h - 24.0).max(1.0);
        }
        match state.drawer_tab {
            DrawerTab::Overview => self.draw_drawer_overview(body_r, state, row),
            DrawerTab::Scheduling => self.draw_drawer_scheduling(body_r, row),
            DrawerTab::Modules => self.draw_drawer_modules(body_r),
            DrawerTab::ThreadsHandles => self.draw_drawer_threads_and_handles(body_r, row),
            #[cfg(feature = "plus")]
            DrawerTab::Privileges => self.draw_drawer_privileges(body_r, row),
            #[cfg(not(feature = "plus"))]
            DrawerTab::Privileges => {}
        }
    }

    #[cfg(feature = "plus")]
    #[inline(never)]
    pub(crate) fn draw_drawer_privileges(&mut self, r: Rect, row: &ProcessRow) {
        let t = self.theme;
        let cw = (r.w - 16.0).max(80.0);
        let is_en = velt_core::i18n::is_en();
        let mut buf = std::mem::take(&mut self.fmt_buf);
        let selected = self.selected_privileges.take();
        let list = selected
            .as_ref()
            .filter(|(pid, ct, _)| *pid == row.pid && *ct == row.create_time)
            .map(|(_, _, list)| list.as_slice())
            .unwrap_or(&[]);
        let row_h = 28.0;
        let content_h = 30.0 + list.len() as f32 * row_h + 8.0;
        self.drawer_scroll.viewport = r;
        self.drawer_scroll.content_h = content_h;
        let max_scroll = (content_h - r.h).max(0.0);
        if self.drawer_scroll.offset > max_scroll {
            self.drawer_scroll.offset = max_scroll;
            self.drawer_scroll.target = max_scroll;
        }
        let hit_start = self.hit_regions.len();
        let clip = self.painter.push_clip(r);
        let mut y = (r.y - self.drawer_scroll.offset).round();
        buf.clear();
        let _ = write!(
            buf,
            "{} ({})",
            if is_en {
                "Token Privileges"
            } else {
                "令牌特权"
            },
            list.len()
        );
        self.painter.draw_text(
            &buf,
            Rect::new(r.x, y, cw, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        y += 24.0;
        if list.is_empty() {
            self.painter.draw_text(
                if is_en {
                    "No privilege data for this process."
                } else {
                    "暂无该进程的令牌特权数据。"
                },
                Rect::new(r.x, y + 8.0, cw, 24.0),
                FontStyle::Small,
                TextAlign::Center,
                &t.text_3,
            );
        }
        for (name, enabled) in list {
            let cy = y;
            y += row_h;
            if cy + row_h < r.y || cy > r.y + r.h {
                continue;
            }
            let pr = Rect::new(r.x, cy, cw, 24.0);
            self.painter.fill_rounded_rect(pr, 6.0, &t.subtle);
            self.painter.draw_text(
                name.as_ref(),
                Rect::new(pr.x + 8.0, pr.y, (pr.w - 96.0).max(40.0), pr.h),
                FontStyle::SmallMono,
                TextAlign::Left,
                if *enabled { &t.text_1 } else { &t.text_3 },
            );
            let toggle_w = 74.0;
            let btn_r = Rect::new(pr.x + pr.w - toggle_w - 4.0, pr.y + 1.0, toggle_w, 22.0);
            let lbl = if *enabled {
                if is_en { "Enabled" } else { "已启用" }
            } else if is_en {
                "Disabled"
            } else {
                "已关闭"
            };
            let hov =
                !self.any_overlay_open() && btn_r.contains(self.hover_pos.0, self.hover_pos.1);
            let bg = if *enabled {
                t.accent_soft
            } else if hov {
                t.hover
            } else {
                t.track
            };
            self.painter.fill_rounded_rect(btn_r, 5.0, &bg);
            self.painter.stroke_rounded_rect(
                btn_r,
                5.0,
                1.0,
                if *enabled { &t.accent } else { &t.border },
            );
            self.painter.draw_text(
                lbl,
                btn_r,
                FontStyle::Small,
                TextAlign::Center,
                if *enabled { &t.accent } else { &t.text_2 },
            );
            self.push_hit(
                btn_r,
                UiAction::PlusToggleProcessPrivilege(
                    row.pid,
                    row.create_time,
                    std::sync::Arc::clone(name),
                    !*enabled,
                ),
            );
        }
        drop(clip);
        self.clip_regions_since(
            hit_start,
            self.dbl_regions.len(),
            self.rclick_regions.len(),
            r,
        );
        self.drawer_scroll
            .draw_drawer_scrollbar(&self.painter, t, r, content_h);
        self.selected_privileges = selected;
        self.fmt_buf = buf;
    }
    pub(crate) fn draw_drawer_scrollbar(&self, list_r: Rect, content_h: f32) {
        self.drawer_scroll
            .draw_drawer_scrollbar(&self.painter, self.theme, list_r, content_h);
    }

    pub(crate) fn inspector_paths<'a>(
        &'a self,
        pid: u32,
        created: i64,
        image_path: &'a str,
    ) -> [(&'static str, &'a str, Option<UiAction>); 2] {
        use velt_core::WorkingDirectory;
        let sp = &velt_core::i18n::strings().ui_processes;
        // Match VeltApp::process_exe_path. Neither the image nor its parent is a CWD fallback.
        let exe = self
            .selected_detail
            .as_ref()
            .filter(|d| d.pid == pid && !d.exe_path.is_empty())
            .map_or(image_path, |d| d.exe_path.as_str());
        let (cwd, action) =
            match self.working_directory_for(velt_core::ProcessKey::new(pid, created)) {
                Some(WorkingDirectory::Path(path)) if !path.is_empty() => (
                    path.as_str(),
                    Some(UiAction::CopyWorkingDirectory(pid, created)),
                ),
                Some(WorkingDirectory::AccessDenied) => (sp.cwd_denied, None),
                Some(WorkingDirectory::UnsupportedArchitecture) => (sp.cwd_unsupported, None),
                _ => (sp.cwd_unavailable, None),
            };
        [
            (sp.kv_working_directory, cwd, action),
            (
                sp.kv_exe_path,
                if exe.is_empty() { "—" } else { exe },
                (!exe.is_empty()).then_some(UiAction::CopyInspectorPath(pid, created)),
            ),
        ]
    }

    #[inline(never)]
    pub(crate) fn draw_drawer_overview(&mut self, r: Rect, state: &AppState, row: &ProcessRow) {
        let mut label_buf = std::mem::take(&mut self.label_buf);
        let t = self.theme;
        // Keep elapsed time frozen with the displayed snapshot, including paused sampling.
        let time_key = (row.create_time, state.view_rev);
        if self.process_time_key != Some(time_key) {
            self.process_time_text = format!(
                "{} · {}",
                format_filetime_local(row.create_time),
                format_process_uptime(row.create_time)
            );
            self.process_time_key = Some(time_key);
        }
        let key = velt_core::ProcessKey::new(row.pid, row.create_time);
        let rule_count = state.leak_detector.memory_rule_matches(key).count();
        let extra_rule_height = |kind| {
            if kind == velt_state::AnomalyKind::RuleMemory {
                rule_count as f32 * 20.0
            } else {
                0.0
            }
        };
        let pending_rates = state.latest.as_ref().is_some_and(|s| {
            s.summary.pid_rates_pending.contains(&key) || s.summary.process_net_pending
        });
        let leak_card_h = state
            .leak_detector
            .alerts_for(key)
            .map(|alert| 180.0 + extra_rule_height(alert.kind))
            .sum::<f32>()
            + if pending_rates { 24.0 } else { 0.0 };
        let cw = (r.w - 16.0).max(80.0);
        let stacked = velt_core::i18n::is_en() && cw < 360.0 * self.font_scale_pct as f32 / 100.0;
        let row_h = if stacked { 46.0 } else { 28.0 };
        let line_h = if stacked { 21.0 } else { row_h };
        let value_dy = if stacked { 20.0 } else { 0.0 };
        let rows = if row.webview_host_name.is_empty() {
            7.0
        } else {
            8.0
        };
        let path_layout = self
            .inspector_paths(row.pid, row.create_time, &row.exe_path)
            .map(|(label, value, action)| {
                let label_width = self
                    .painter
                    .measure_text_width(label, FontStyle::Small)
                    .ceil()
                    + 12.0;
                let available = cw - label_width - if action.is_some() { 28.0 } else { 0.0 };
                if self.painter.measure_text_width(value, FontStyle::SmallMono) <= available - 2.0 {
                    (label_width, 28.0)
                } else {
                    (0.0, 30.0 + self.painter.path_text_height(value, cw))
                }
            });
        let content_h = rows * row_h + path_layout[0].1 + path_layout[1].1 + 44.0 + leak_card_h;
        self.drawer_scroll.viewport = r;
        self.drawer_scroll.content_h = content_h;
        self.clamp_drawer_scroll(r.h, content_h);

        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(r);

        let mut y = r.y - self.drawer_scroll.offset;
        let mut buf = std::mem::take(&mut self.fmt_buf);

        let sp = &velt_core::i18n::strings().ui_processes;
        if pending_rates {
            self.painter.draw_text(
                sp.inspector_net_gpu_pending,
                Rect::new(r.x, y, cw, 20.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.amber,
            );
            y += 24.0;
        }
        for alert in state.leak_detector.alerts_for(key) {
            let card_r = Rect::new(r.x, y, cw, 170.0 + extra_rule_height(alert.kind));
            let color = if alert.kind.severity() >= 2 {
                t.danger
            } else {
                t.amber
            };
            self.painter.fill_rounded_rect(card_r, 8.0, &t.subtle);
            let title = format_text(
                &mut buf,
                format_args!("{} · {}", alert.kind.label(), alert.phase.label()),
            );
            self.painter.draw_text(
                title,
                Rect::new(r.x + 10.0, y + 8.0, cw - 20.0, 18.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &color,
            );
            label_buf.clear();
            let _ = write!(
                label_buf,
                "{}{}",
                alert.updated_ms.saturating_sub(alert.since_ms) / 1000,
                sp.sec_suffix
            );
            write_anomaly_value(&mut label_buf, alert.kind, alert.baseline_value);
            label_buf.push_str(" → ");
            write_anomaly_value(&mut label_buf, alert.kind, alert.current_value);
            self.painter.draw_text(
                &label_buf,
                Rect::new(r.x + 10.0, y + 30.0, cw - 20.0, 18.0),
                FontStyle::SmallMono,
                TextAlign::Left,
                &t.text_2,
            );
            label_buf.clear();
            if alert.kind == velt_state::AnomalyKind::Hung {
                label_buf.push_str(sp.recovery_hung_cond);
            } else {
                label_buf.push_str(sp.trigger_ge);
                write_anomaly_value(&mut label_buf, alert.kind, alert.threshold);
                label_buf.push_str(sp.recover_le);
                write_anomaly_value(&mut label_buf, alert.kind, alert.recovery_threshold);
            }
            self.painter.draw_text(
                &label_buf,
                Rect::new(r.x + 10.0, y + 51.0, cw - 20.0, 18.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
            self.painter.draw_text(
                alert.kind.threshold_label(),
                Rect::new(r.x + 10.0, y + 72.0, cw - 20.0, 18.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            if alert.kind == velt_state::AnomalyKind::RuleMemory {
                for (id, threshold) in state.leak_detector.memory_rule_matches(key) {
                    label_buf.clear();
                    let _ = write!(label_buf, "{}{id} · ≥ ", sp.rule_prefix);
                    write_anomaly_value(&mut label_buf, alert.kind, threshold);
                    self.painter.draw_text(
                        &label_buf,
                        Rect::new(r.x + 10.0, y + 92.0, cw - 20.0, 18.0),
                        FontStyle::Small,
                        TextAlign::Left,
                        &t.text_2,
                    );
                    y += 20.0;
                }
            }
            let action = anomaly_suggestion(alert, row);
            self.draw_outline_btn(
                Rect::new(r.x + 10.0, y + 99.0, cw - 20.0, 26.0),
                action.0,
                false,
                false,
                action.1,
            );
            let bw = (cw - 28.0) / 2.0;
            self.draw_outline_btn(
                Rect::new(r.x + 10.0, y + 132.0, bw, 26.0),
                if alert.muted {
                    sp.btn_muted_instance
                } else {
                    sp.btn_mute_instance
                },
                alert.muted,
                false,
                UiAction::MuteAnomaly(key),
            );
            self.draw_outline_btn(
                Rect::new(r.x + 18.0 + bw, y + 132.0, bw, 26.0),
                sp.btn_ignore_app,
                false,
                false,
                UiAction::IgnoreAnomalyProgram(key),
            );
            y += 180.0;
        }

        // Keep the project directory near the top. Short paths fit in one row;
        // long ones use the full drawer width and scroll with the rest of the details.
        let mut buttons = [None, None];
        for (idx, (label, value, action)) in self
            .inspector_paths(row.pid, row.create_time, &row.exe_path)
            .into_iter()
            .enumerate()
        {
            let (left, height) = path_layout[idx];
            let wrapped = left == 0.0;
            let copy = Rect::new(r.x + cw - 24.0, y, 24.0, 24.0);
            let value_w = cw
                - left
                - if action.is_some() && !wrapped {
                    28.0
                } else {
                    0.0
                };
            self.painter.draw_text(
                label,
                Rect::new(r.x, y, cw - 28.0, 24.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            let color = if action.is_some() { t.text_1 } else { t.text_3 };
            if wrapped {
                self.painter.draw_text(
                    value,
                    Rect::new(r.x, y + 23.0, cw, height - 28.0),
                    FontStyle::SmallMonoWrap,
                    TextAlign::Left,
                    &color,
                );
            } else {
                self.painter.draw_text(
                    value,
                    Rect::new(r.x + left, y, value_w, 24.0),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &color,
                );
            }
            if let Some(action) = action {
                let hover =
                    !self.any_overlay_open() && copy.contains(self.hover_pos.0, self.hover_pos.1);
                if hover {
                    self.painter
                        .fill_rounded_rect(copy, 5.0, &fade_color(t.ink, 0.06));
                }
                self.painter.draw_ui_glyph(
                    UiGlyph::Copy,
                    Rect::new(copy.x + 6.0, copy.y + 6.0, 12.0, 12.0),
                    if hover { t.text_1 } else { t.text_2 },
                );
                buttons[idx] = Some((copy, action));
            }
            y += height;
        }
        for (rect, action) in buttons.into_iter().flatten() {
            self.push_hit(rect, action);
        }
        self.painter
            .draw_line(r.x, y + 2.0, r.x + cw, y + 2.0, 1.0, &t.border);
        y += 10.0;

        // Clean borderless <dl> key-value rows matching Inspector.tsx (label left, value right)
        let lbl_w = if stacked {
            cw
        } else if velt_core::i18n::is_en() {
            156.0
        } else {
            108.0
        };
        let offset = if stacked { 0.0 } else { lbl_w };
        let val_x = r.x + offset;
        let val_w = (cw - offset).max(60.0);
        let draw_dl =
            |painter: &crate::painter::Painter, y_pos: f32, label: &str, val: &str, mono: bool| {
                painter.draw_text(
                    label,
                    Rect::new(r.x, y_pos, lbl_w, line_h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
                painter.draw_text(
                    val,
                    Rect::new(val_x, y_pos + value_dy, val_w, line_h),
                    if mono {
                        FontStyle::SmallMono
                    } else {
                        FontStyle::Small
                    },
                    if stacked {
                        TextAlign::Left
                    } else {
                        TextAlign::Right
                    },
                    &t.text_1,
                );
            };

        let status_str = if row.is_hung {
            sp.status_hung
        } else if row.is_suspended {
            sp.status_suspended
        } else if row.is_efficiency_mode {
            sp.status_eco
        } else {
            sp.status_running
        };
        draw_dl(&self.painter, y, sp.col_status, status_str, false);
        y += row_h;

        let user_str = if row.user.is_empty() {
            "—"
        } else {
            &row.user
        };
        let user_sess = format_text(
            &mut buf,
            format_args!("{user_str} · Session {}", row.session_id),
        );
        draw_dl(&self.painter, y, sp.kv_user, user_sess, false);
        y += row_h;

        draw_dl(
            &self.painter,
            y,
            sp.kv_start_uptime,
            &self.process_time_text,
            true,
        );
        y += row_h;

        label_buf.clear();
        write_mem_unit(&mut label_buf, row.memory_bytes, self.byte_unit);
        label_buf.push_str(" / ");
        write_mem_unit(&mut label_buf, row.commit_bytes, self.byte_unit);
        draw_dl(&self.painter, y, sp.kv_private_commit, &label_buf, true);
        y += row_h;

        draw_dl(
            &self.painter,
            y,
            sp.kv_threads_handles,
            format_text(&mut buf, format_args!("{} / {}", row.threads, row.handles)),
            true,
        );
        y += row_h;

        label_buf.clear();
        write_mem_unit(&mut label_buf, row.read_total_bytes, self.byte_unit);
        label_buf.push_str(" / ");
        write_mem_unit(&mut label_buf, row.write_total_bytes, self.byte_unit);
        draw_dl(&self.painter, y, sp.kv_total_io, &label_buf, true);
        y += row_h;

        draw_dl(
            &self.painter,
            y,
            sp.kv_cpu_ku,
            format_text(
                &mut buf,
                format_args!(
                    "{:.1}% / {:.1}%",
                    Fixed::new(row.kernel_percent),
                    Fixed::new(row.user_percent)
                ),
            ),
            true,
        );
        y += row_h;

        if !row.webview_host_name.is_empty() {
            draw_dl(
                &self.painter,
                y,
                sp.kv_webview_host,
                row.webview_host_name.as_ref(),
                false,
            );
            y += row_h;
        }

        // Clean signature status line matching Inspector.tsx footer
        let trust_ref = self
            .selected_trust
            .as_ref()
            .filter(|(pid, _)| *pid == row.pid)
            .map(|(_, tr)| tr);
        let (pub_verified, pub_text) = match trust_ref {
            Some(tr) => match (&tr.status, tr.signer.as_deref()) {
                (SignatureStatus::Verified, Some(signer)) => (true, signer),
                (SignatureStatus::Verified, None) => (true, sp.sig_verified_trusted),
                (SignatureStatus::Unsigned, _) => (false, sp.sig_unsigned),
                (SignatureStatus::Invalid(_), Some(signer)) => (false, signer),
                (SignatureStatus::Invalid(_), None) => (false, sp.sig_invalid),
                (SignatureStatus::Unknown, _) => (false, sp.sig_unknown),
            },
            None => (false, sp.sig_checking_ellipsis),
        };
        if pub_verified {
            self.painter.draw_ui_glyph(
                UiGlyph::ShieldCheck,
                Rect::new(r.x, y + 4.0, 13.0, 13.0),
                t.success,
            );
            self.painter.draw_text(
                pub_text,
                Rect::new(r.x + 18.0, y, (cw - 18.0).max(40.0), 20.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
        } else {
            self.painter.draw_text(
                pub_text,
                Rect::new(r.x, y, cw, 20.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        }
        self.fmt_buf = buf;
        drop(_clip);
        self.clip_regions_since(hit_start, dbl_start, rclick_start, r);
        self.draw_drawer_scrollbar(r, content_h);
        self.label_buf = label_buf;
    }

    #[inline(never)]
    pub(crate) fn draw_drawer_scheduling(&mut self, r: Rect, row: &ProcessRow) {
        let mut label_buf = std::mem::take(&mut self.label_buf);
        let t = self.theme;
        let sp = &velt_core::i18n::strings().ui_processes;
        let cores = self
            .selected_detail
            .as_ref()
            .filter(|d| d.pid == row.pid)
            .map(|d| d.system_affinity_mask.count_ones().min(16) as usize)
            .unwrap_or(8);
        let core_rows = cores.div_ceil(4);
        let cw = (r.w - 16.0).max(80.0);
        let content_h = 340.0 + core_rows as f32 * 30.0 + 16.0;
        self.drawer_scroll.viewport = r;
        self.drawer_scroll.content_h = content_h;
        self.clamp_drawer_scroll(r.h, content_h);

        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(r);
        let mut y = r.y - self.drawer_scroll.offset;

        let quick_w = ((cw - 12.0) / 3.0).max(60.0);
        let loc_r = Rect::new(r.x, y, quick_w, 26.0);
        let trim_r = Rect::new(r.x + quick_w + 6.0, y, quick_w, 26.0);
        let wait_r = Rect::new(r.x + (quick_w + 6.0) * 2.0, y, quick_w, 26.0);
        let is_en = velt_core::i18n::is_en();
        self.draw_outline_icon_btn(
            loc_r,
            UiGlyph::Folder,
            if is_en { "Location" } else { "打开位置" },
            false,
            false,
            UiAction::OpenSelectedLocation,
        );
        self.draw_outline_icon_btn(
            trim_r,
            UiGlyph::Scissors,
            sp.btn_trim_mem,
            false,
            false,
            UiAction::EmptyWorkingSetPid(row.pid, row.create_time),
        );
        self.draw_outline_icon_btn(
            wait_r,
            UiGlyph::Activity,
            sp.btn_wait_chain_short,
            false,
            false,
            UiAction::AnalyzeWaitChain(velt_core::ProcessKey::new(row.pid, row.create_time)),
        );
        y += 34.0;

        let hash_btn_w = ((cw - 8.0) * 0.5).max(88.0);
        let sha_r = Rect::new(r.x, y, hash_btn_w, 24.0);
        let vt_r = Rect::new(r.x + hash_btn_w + 8.0, y, hash_btn_w, 24.0);
        self.draw_outline_btn(
            sha_r,
            sp.btn_copy_sha256,
            false,
            false,
            UiAction::CopyProcessSha256Pid(row.pid),
        );
        self.draw_outline_btn(
            vt_r,
            sp.btn_query_hash,
            false,
            false,
            UiAction::LookupProcessFileHashPid(row.pid),
        );
        y += 34.0;

        let cur_prio = self
            .selected_detail
            .as_ref()
            .filter(|d| d.pid == row.pid)
            .map(|d| d.priority_class);
        let prio_label = match cur_prio {
            Some(PriorityClass::Idle) => sp.prio_idle,
            Some(PriorityClass::BelowNormal) => sp.prio_below_normal,
            Some(PriorityClass::Normal) => sp.prio_normal,
            Some(PriorityClass::AboveNormal) => sp.prio_above_normal,
            Some(PriorityClass::High) => sp.prio_high,
            Some(PriorityClass::Realtime) => sp.prio_realtime,
            None => "—",
        };
        self.painter.draw_text(
            sp.label_cpu_prio,
            Rect::new(r.x, y, 120.0, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            prio_label,
            Rect::new(r.x + cw - 96.0, y, 96.0, 16.0),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_2,
        );
        y += 22.0;

        let p_seg = Rect::new(r.x, y, cw, 26.0);
        let prio_items = [
            widgets::SegmentItem {
                label: sp.prio_idle,
                active: cur_prio == Some(PriorityClass::Idle),
                width: None,
            },
            widgets::SegmentItem {
                label: sp.prio_below_normal,
                active: cur_prio == Some(PriorityClass::BelowNormal),
                width: None,
            },
            widgets::SegmentItem {
                label: sp.prio_normal,
                active: cur_prio == Some(PriorityClass::Normal),
                width: None,
            },
            widgets::SegmentItem {
                label: sp.prio_above_normal,
                active: cur_prio == Some(PriorityClass::AboveNormal),
                width: None,
            },
            widgets::SegmentItem {
                label: sp.prio_high,
                active: cur_prio == Some(PriorityClass::High),
                width: None,
            },
        ];
        widgets::draw_segmented_control(
            &self.painter,
            &t,
            self.hover_pos,
            false,
            &mut self.hit_regions,
            p_seg,
            &prio_items,
            widgets::SegmentStyle::Compact,
            FontStyle::Small,
            &mut |i| {
                UiAction::SetPrioritySelected(match i {
                    0 => PriorityClass::Idle,
                    1 => PriorityClass::BelowNormal,
                    2 => PriorityClass::Normal,
                    3 => PriorityClass::AboveNormal,
                    _ => PriorityClass::High,
                })
            },
        );
        y += 40.0;

        let cur_io = self
            .selected_detail
            .as_ref()
            .filter(|d| d.pid == row.pid)
            .and_then(|d| d.io_priority);
        self.painter.draw_text(
            sp.label_io_prio,
            Rect::new(r.x, y, 120.0, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            cur_io.map_or("—", IoPriority::label),
            Rect::new(r.x + cw - 80.0, y, 80.0, 16.0),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_2,
        );
        y += 22.0;

        let io_seg = Rect::new(r.x, y, cw, 26.0);
        let io_items = [
            widgets::SegmentItem {
                label: sp.io_very_low,
                active: cur_io == Some(IoPriority::VeryLow),
                width: None,
            },
            widgets::SegmentItem {
                label: sp.prio_idle,
                active: cur_io == Some(IoPriority::Low),
                width: None,
            },
            widgets::SegmentItem {
                label: sp.prio_normal,
                active: cur_io == Some(IoPriority::Normal),
                width: None,
            },
            widgets::SegmentItem {
                label: sp.prio_high,
                active: cur_io == Some(IoPriority::High),
                width: None,
            },
        ];
        widgets::draw_segmented_control(
            &self.painter,
            &t,
            self.hover_pos,
            false,
            &mut self.hit_regions,
            io_seg,
            &io_items,
            widgets::SegmentStyle::Compact,
            FontStyle::Small,
            &mut |i| {
                UiAction::SetIoPrioritySelected(match i {
                    0 => IoPriority::VeryLow,
                    1 => IoPriority::Low,
                    2 => IoPriority::Normal,
                    _ => IoPriority::High,
                })
            },
        );
        y += 40.0;

        let cur_mp = self
            .selected_detail
            .as_ref()
            .filter(|d| d.pid == row.pid)
            .and_then(|d| d.memory_priority);
        self.painter.draw_text(
            sp.label_mem_prio,
            Rect::new(r.x, y, 150.0, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        let mp_lbl = match cur_mp {
            Some(1) => sp.mem_prio_1,
            Some(2) => sp.mem_prio_2,
            Some(3) => sp.mem_prio_3,
            Some(4) => sp.mem_prio_4,
            Some(5) => sp.mem_prio_5,
            _ => "—",
        };
        self.painter.draw_text(
            mp_lbl,
            Rect::new(r.x + cw - 96.0, y, 96.0, 16.0),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_2,
        );
        y += 22.0;

        let mp_seg = Rect::new(r.x, y, cw, 26.0);
        let mp_items = [
            widgets::SegmentItem {
                label: "1",
                active: cur_mp == Some(1),
                width: None,
            },
            widgets::SegmentItem {
                label: "2",
                active: cur_mp == Some(2),
                width: None,
            },
            widgets::SegmentItem {
                label: "3",
                active: cur_mp == Some(3),
                width: None,
            },
            widgets::SegmentItem {
                label: "4",
                active: cur_mp == Some(4),
                width: None,
            },
            widgets::SegmentItem {
                label: "5",
                active: cur_mp == Some(5),
                width: None,
            },
        ];
        widgets::draw_segmented_control(
            &self.painter,
            &t,
            self.hover_pos,
            false,
            &mut self.hit_regions,
            mp_seg,
            &mp_items,
            widgets::SegmentStyle::Compact,
            FontStyle::SmallMono,
            &mut |i| UiAction::SetMemoryPrioritySelected((i + 1) as u32),
        );
        y += 40.0;

        let diag_w = ((cw - 8.0) * 0.5).max(88.0);
        let dump_r = Rect::new(r.x, y, diag_w, 26.0);
        let dbg_r = Rect::new(r.x + diag_w + 8.0, y, diag_w, 26.0);
        self.draw_outline_btn(
            dump_r,
            sp.btn_create_dump,
            false,
            false,
            UiAction::WriteMinidumpPid(row.pid, row.create_time),
        );
        self.draw_outline_btn(
            dbg_r,
            sp.btn_attach_debugger,
            false,
            false,
            UiAction::AttachDebuggerPid(row.pid, row.create_time),
        );
        y += 38.0;

        self.painter.draw_text(
            sp.label_affinity,
            Rect::new(r.x, y, 160.0, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        let preset_btns = [
            (AffinityPreset::All, sp.affinity_all, 34.0),
            (AffinityPreset::PCores, sp.affinity_pcores, 46.0),
            (AffinityPreset::ECores, sp.affinity_ecores, 46.0),
        ];
        let mut px_right = r.x + cw;
        for (preset, lbl, w) in preset_btns.into_iter().rev() {
            px_right -= w;
            let br = Rect::new(px_right, y, w, 16.0);
            self.painter
                .draw_text(lbl, br, FontStyle::Small, TextAlign::Right, &t.text_2);
            self.push_hit(br, UiAction::SetAffinityPreset(preset));
            px_right -= 6.0;
        }
        y += 22.0;

        let mask = self
            .selected_detail
            .as_ref()
            .filter(|d| d.pid == row.pid)
            .map(|d| d.affinity_mask)
            .unwrap_or(0);
        let cores = self
            .selected_detail
            .as_ref()
            .filter(|d| d.pid == row.pid)
            .map(|d| d.system_affinity_mask.count_ones().min(16) as usize)
            .unwrap_or(8);
        let cell_w = (cw - 15.0) / 4.0;
        for c in 0..cores {
            let col = c % 4;
            let row_i = c / 4;
            let cy = y + row_i as f32 * 30.0;
            if cy + 25.0 < r.y || cy > r.y + r.h {
                continue;
            }
            let cr = Rect::new(r.x + col as f32 * (cell_w + 5.0), cy, cell_w, 25.0);
            let on = (mask & (1usize << c)) != 0;
            let (bg, fg) = if on {
                (t.ink, t.accent_inv)
            } else {
                (
                    fade_color(
                        t.ink,
                        if t.mode == ThemeMode::Dark {
                            0.10
                        } else {
                            0.075
                        },
                    ),
                    t.text_3,
                )
            };
            self.painter.fill_rounded_rect(cr, 5.0, &bg);
            let label = format_text(
                &mut label_buf,
                format_args!("{}{c}", if c < 100 { "CPU " } else { "C" }),
            );
            self.painter
                .draw_text(label, cr, FontStyle::SmallMono, TextAlign::Center, &fg);
            self.push_hit(cr, UiAction::ToggleCoreAffinity(c));
        }
        drop(_clip);
        self.clip_regions_since(hit_start, dbl_start, rclick_start, r);
        self.draw_drawer_scrollbar(r, content_h);
        self.label_buf = label_buf;
    }

    #[inline(never)]
    pub(crate) fn draw_drawer_threads_and_handles(&mut self, r: Rect, row: &ProcessRow) {
        let t = self.theme;
        let cw = (r.w - 16.0).max(80.0);
        let thread_hdr_h = 22.0;
        let thread_stride = 42.0;
        let handle_hdr_h = 26.0;
        let handle_stride = 34.0;
        let threads_len = self.selected_threads.len();
        let handles_len = self.selected_handles.len();

        let threads_block_h = if threads_len == 0 {
            28.0
        } else {
            threads_len as f32 * thread_stride
        };
        let handles_block_h = if handles_len == 0 {
            28.0
        } else {
            handles_len as f32 * handle_stride
        };
        let content_h =
            thread_hdr_h + threads_block_h + 10.0 + handle_hdr_h + handles_block_h + 6.0;
        self.drawer_scroll.viewport = r;
        self.drawer_scroll.content_h = content_h;
        let max_scroll = (content_h - r.h).max(0.0);
        if self.drawer_scroll.offset > max_scroll {
            self.drawer_scroll.offset = max_scroll;
            self.drawer_scroll.target = max_scroll;
        }

        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let _clip = self.painter.push_clip(r);

        let sp = &velt_core::i18n::strings().ui_processes;
        let mut y = (r.y - self.drawer_scroll.offset).round();
        if y + 16.0 >= r.y && y <= r.y + r.h {
            self.painter.draw_text(
                format_text(
                    &mut self.fmt_buf,
                    format_args!("{}{})", sp.threads_header_prefix, row.threads),
                ),
                Rect::new(r.x, y, 160.0, 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            self.painter.draw_text(
                sp.threads_col_hint,
                Rect::new(r.x + cw - 140.0, y, 140.0, 16.0),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_3,
            );
        }
        y += thread_hdr_h;

        if threads_len == 0 {
            if y + 24.0 >= r.y && y <= r.y + r.h {
                self.painter.draw_text(
                    self.detail_notice.unwrap_or(sp.threads_empty),
                    Rect::new(r.x, y, cw, 24.0),
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_3,
                );
            }
            y += 28.0;
        } else {
            let mut idx = 0usize;
            while idx < threads_len {
                let ry = y + idx as f32 * thread_stride;
                if ry + 38.0 >= r.y && ry <= r.y + r.h {
                    let th = &self.selected_threads[idx];
                    let mr = Rect::new(r.x, ry, cw, 38.0);
                    self.painter.fill_rounded_rect(mr, 7.0, &t.subtle);
                    let st = match th.state {
                        ThreadState::Running => "Running",
                        ThreadState::Ready => "Ready",
                        ThreadState::Waiting => "Waiting",
                        ThreadState::Standby => "Standby",
                        ThreadState::Terminated => "Terminated",
                        ThreadState::Transition => "Transition",
                        ThreadState::Initialized => "Init",
                        ThreadState::Unknown => "Unknown",
                    };
                    let btn_w = 56.0;
                    let text_w = (mr.w - btn_w - 24.0).max(60.0);
                    self.painter.draw_text(
                        format_text(&mut self.fmt_buf, format_args!("TID {} · {}", th.tid, st)),
                        Rect::new(mr.x + 9.0, mr.y + 3.0, text_w, 16.0),
                        FontStyle::SmallMono,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    let cpu_ms = (th.kernel_time_100ns + th.user_time_100ns) / 10_000;
                    self.painter.draw_text(
                        format_text(
                            &mut self.fmt_buf,
                            format_args!("P{} · {cpu_ms}ms · {}", th.priority, th.wait_reason),
                        ),
                        Rect::new(mr.x + 9.0, mr.y + 19.0, text_w, 15.0),
                        FontStyle::SmallMono,
                        TextAlign::Left,
                        &t.text_3,
                    );
                    let is_suspended = th.wait_reason == "Suspended";
                    let btn_r = Rect::new(mr.x + mr.w - btn_w - 8.0, mr.y + 8.0, btn_w, 22.0);
                    let (btn_lbl, btn_act) = if is_suspended {
                        (sp.btn_resume, UiAction::ResumeThread(th.tid))
                    } else {
                        (sp.btn_pause_thread, UiAction::SuspendThread(th.tid))
                    };
                    self.draw_outline_btn(btn_r, btn_lbl, false, false, btn_act);
                }
                idx += 1;
            }
            y += threads_len as f32 * thread_stride;
        }

        y += 10.0;
        if y + 18.0 >= r.y && y <= r.y + r.h {
            self.painter.draw_text(
                format_text(
                    &mut self.fmt_buf,
                    format_args!(
                        "{}{}) {}",
                        sp.handles_header_prefix,
                        handles_len,
                        if handles_len > 0 {
                            self.handles_notice.unwrap_or("")
                        } else {
                            ""
                        }
                    ),
                ),
                Rect::new(r.x, y + 4.0, cw, 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        }
        y += handle_hdr_h;

        if handles_len == 0 {
            if y + 24.0 >= r.y && y <= r.y + r.h {
                self.painter.draw_text(
                    self.handles_notice.unwrap_or(sp.handles_empty),
                    Rect::new(r.x, y, cw, 24.0),
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_3,
                );
            }
        } else {
            let handles = std::mem::take(&mut self.selected_handles);
            #[cfg(feature = "plus")]
            let is_en = velt_core::i18n::is_en();
            #[cfg(feature = "plus")]
            let can_close = row.create_time > 0;
            #[cfg(feature = "plus")]
            let pending = self.plus.pending_force_close;
            for (idx, h) in handles.iter().enumerate() {
                let ry = y + idx as f32 * handle_stride;
                if ry + 30.0 < r.y || ry > r.y + r.h {
                    continue;
                }
                let mr = Rect::new(r.x, ry, cw, 30.0);
                let r_hov =
                    !self.any_overlay_open() && mr.contains(self.hover_pos.0, self.hover_pos.1);
                self.painter
                    .fill_rounded_rect(mr, 7.0, if r_hov { &t.hover } else { &t.subtle });
                let badge_r = Rect::new(mr.x + 8.0, mr.y + 5.0, 52.0, 20.0);
                self.draw_mini_badge(badge_r, &h.kind);
                #[cfg(feature = "plus")]
                let closable = can_close && h.handle_value != 0 && h.object_address != 0;
                #[cfg(feature = "plus")]
                let is_pending = closable
                    && pending.is_some_and(|p| {
                        p.pid == row.pid
                            && p.create_time == row.create_time
                            && p.handle_value == h.handle_value as u64
                            && p.object_address == h.object_address
                    });
                #[cfg(feature = "plus")]
                let reserve = if !closable {
                    0.0
                } else if is_pending {
                    128.0
                } else if r_hov {
                    58.0
                } else {
                    0.0
                };
                #[cfg(not(feature = "plus"))]
                let reserve = 0.0;
                self.painter.draw_text(
                    &h.target,
                    Rect::new(
                        badge_r.x + 58.0,
                        mr.y,
                        (mr.w - 74.0 - reserve).max(30.0),
                        mr.h,
                    ),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &t.text_2,
                );
                #[cfg(feature = "plus")]
                if closable {
                    if is_pending {
                        let cancel_r = Rect::new(mr.x + mr.w - 62.0, mr.y + 4.0, 56.0, 22.0);
                        let ok_r = Rect::new(mr.x + mr.w - 124.0, mr.y + 4.0, 56.0, 22.0);
                        self.draw_outline_btn(
                            cancel_r,
                            if is_en { "Cancel" } else { "取消" },
                            false,
                            false,
                            UiAction::PlusCancelForceClose,
                        );
                        self.draw_outline_btn(
                            ok_r,
                            if is_en { "Confirm" } else { "确认强关" },
                            false,
                            true,
                            UiAction::PlusForceCloseHandle(
                                row.pid,
                                row.create_time,
                                h.handle_value as u64,
                                h.object_address,
                                h.object_type_index,
                            ),
                        );
                    } else if r_hov {
                        let close_r = Rect::new(mr.x + mr.w - 54.0, mr.y + 4.0, 48.0, 22.0);
                        self.draw_outline_btn(
                            close_r,
                            if is_en { "Close" } else { "强关" },
                            false,
                            false,
                            UiAction::PlusArmForceClose(
                                row.pid,
                                row.create_time,
                                h.handle_value as u64,
                                h.object_address,
                                h.object_type_index,
                            ),
                        );
                    }
                }
            }
            self.selected_handles = handles;
        }
        drop(_clip);
        self.clip_regions_since(hit_start, dbl_start, rclick_start, r);
        self.draw_drawer_scrollbar(r, content_h);
    }

    #[inline(never)]
    pub(crate) fn draw_drawer_modules(&mut self, r: Rect) {
        let t = self.theme;
        let sp = &velt_core::i18n::strings().ui_processes;
        let cw = (r.w - 16.0).max(80.0);
        self.painter.draw_text(
            format_text(
                &mut self.fmt_buf,
                format_args!(
                    "{}{})",
                    sp.modules_header_prefix,
                    self.selected_modules.len()
                ),
            ),
            Rect::new(r.x, r.y, 180.0, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            sp.modules_col_hint,
            Rect::new(r.x + cw - 120.0, r.y, 120.0, 16.0),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_3,
        );
        let list_r = Rect::new(r.x, r.y + 24.0, r.w, (r.h - 24.0).max(1.0));
        if self.selected_modules.is_empty() {
            self.painter.draw_text(
                self.detail_notice.unwrap_or(sp.modules_empty),
                Rect::new(list_r.x, list_r.y + 16.0, cw, 24.0),
                FontStyle::Small,
                TextAlign::Center,
                &t.text_3,
            );
            return;
        }
        let stride = 34.0;
        let content_h = self.selected_modules.len() as f32 * stride + 4.0;
        self.drawer_scroll.viewport = list_r;
        self.drawer_scroll.content_h = content_h;
        let max_scroll = (content_h - list_r.h).max(0.0);
        if self.drawer_scroll.offset > max_scroll {
            self.drawer_scroll.offset = max_scroll;
            self.drawer_scroll.target = max_scroll;
        }
        let first_idx = (self.drawer_scroll.offset / stride).floor().max(0.0) as usize;
        let visible_cnt = ((list_r.h / stride).ceil() as usize) + 2;

        let _clip = self.painter.push_clip(list_r);
        for (idx, m) in self
            .selected_modules
            .iter()
            .enumerate()
            .skip(first_idx)
            .take(visible_cnt)
        {
            let ry = (list_r.y + idx as f32 * stride - self.drawer_scroll.offset).round();
            if ry + 30.0 < list_r.y || ry > list_r.y + list_r.h {
                continue;
            }
            let mr = Rect::new(list_r.x, ry, cw, 30.0);
            self.painter.fill_rounded_rect(mr, 7.0, &t.subtle);
            let meta_w = 132.0;
            self.painter.draw_text(
                &m.name,
                Rect::new(mr.x + 9.0, mr.y, (mr.w - meta_w - 18.0).max(60.0), mr.h),
                FontStyle::SmallMono,
                TextAlign::Left,
                &t.text_1,
            );
            self.fmt_buf.clear();
            let _ = write!(self.fmt_buf, "0x{:X} · ", m.base_addr);
            write_mem(&mut self.fmt_buf, u64::from(m.size_bytes));
            self.painter.draw_text(
                &self.fmt_buf,
                Rect::new(mr.x + mr.w - meta_w - 8.0, mr.y, meta_w, mr.h),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_3,
            );
        }
        drop(_clip);
        self.draw_drawer_scrollbar(list_r, content_h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspector_trend_deduplicates_repaints_and_isolates_process_instances() {
        let mut trend = InspectorTrend::default();
        let key = (12, 1234, ViewMode::Pro, 0);
        trend.observe(key, 1000, 2.0);
        trend.observe(key, 1000, 2.0);
        trend.observe(key, 2000, 3.0);
        assert_eq!(trend.samples.to_vec(), [2.0, 3.0]);
        trend.observe((12, 5678, ViewMode::Pro, 0), 2000, 5.0);
        assert_eq!(trend.samples.to_vec(), [5.0]);
        trend.observe((12, 5678, ViewMode::Pro, 1), 2000, 127.0);
        assert_eq!(trend.samples.to_vec(), [127.0]);
    }

    #[test]
    fn compact_stage_leaves_room_for_process_rows() {
        for h in [480., 540., 560., 780., 1440.] {
            let stage = process_stage_height(h);
            let horizon = process_horizon_height(h);
            assert!(h - HEADER_H - stage - horizon - SUBBAR_H - 46.0 >= 150.0);
            assert!((64.0..=104.0).contains(&horizon));
        }
    }
}
