//! Performance tab: CPU, memory, disk, network, and GPU telemetry views.

use crate::painter::{ChartColors, FontStyle, Rect, TextAlign};
use crate::theme::{MetricKind, ThemeMode};
use crate::*;
use velt_state::AppState;

#[cfg(test)]
fn gpu_history_label() -> &'static str {
    velt_core::i18n::strings().ui_performance.gpu_history_label
}

fn port_metric(status: velt_core::SampleStatus, count: usize) -> String {
    let p = &velt_core::i18n::strings().ui_performance;
    match status {
        velt_core::SampleStatus::Ready => fmt_count(count, p.ports_count_suffix),
        velt_core::SampleStatus::NotRequested => p.not_sampled.to_owned(),
        velt_core::SampleStatus::Unavailable => p.sample_failed.to_owned(),
    }
}

fn missing_network(state: &AppState) -> Option<&'static str> {
    use velt_core::NetworkAvailability::*;
    let p = &velt_core::i18n::strings().ui_performance;
    let Some(snapshot) = &state.latest else {
        return Some(p.pending_sample);
    };
    match snapshot
        .summary
        .network_availability_for(state.selected_net_adapter)
    {
        Unavailable => Some(p.sample_failed),
        WarmingUp => Some(p.pending_sample),
        Disconnected => Some(p.disconnected),
        Ready => None,
    }
}

#[test]
fn telemetry_review_distinguishes_port_zero_and_missing() {
    use velt_core::SampleStatus::*;
    let p = &velt_core::i18n::strings().ui_performance;
    assert_eq!(port_metric(Ready, 0), format!("0{}", p.ports_count_suffix));
    assert_eq!(port_metric(NotRequested, 0), p.not_sampled);
    assert_eq!(port_metric(Unavailable, 0), p.sample_failed);
    assert!(!gpu_history_label().is_empty());
}

fn write_compressed_memory_value(
    out: &mut String,
    telemetry_pending: bool,
    compressed_bytes: Option<u64>,
    status: velt_core::MemoryCompressionStatus,
    byte_unit: velt_core::ByteUnit,
) {
    if telemetry_pending {
        out.push('—');
    } else if let Some(bytes) = compressed_bytes {
        write_mem_unit(out, bytes, byte_unit);
    } else {
        let p = &velt_core::i18n::strings().ui_performance;
        match status {
            velt_core::MemoryCompressionStatus::Measured(bytes) => {
                write_mem_unit(out, bytes, byte_unit);
            }
            velt_core::MemoryCompressionStatus::PermissionDenied => {
                out.push_str(p.unavailable_needs_privilege);
            }
            velt_core::MemoryCompressionStatus::Unavailable => {
                out.push_str(p.unavailable);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MemoryCompositionLayout {
    pub(crate) active_used_bytes: u64,
    pub(crate) compressed_bytes: u64,
    pub(crate) cache_bytes: u64,
    pub(crate) avail_bytes: u64,
    pub(crate) active_used_ratio: f32,
    pub(crate) compressed_ratio: f32,
    pub(crate) cache_ratio: f32,
}

pub(crate) fn compute_memory_composition(
    total_bytes: u64,
    used_bytes: u64,
    compressed_bytes: u64,
    cache_bytes: u64,
) -> MemoryCompositionLayout {
    if total_bytes == 0 {
        return MemoryCompositionLayout {
            active_used_bytes: 0,
            compressed_bytes: 0,
            cache_bytes: 0,
            avail_bytes: 0,
            active_used_ratio: 0.0,
            compressed_ratio: 0.0,
            cache_ratio: 0.0,
        };
    }
    let used = used_bytes.min(total_bytes);
    let compressed = compressed_bytes.min(used);
    let active_used = used.saturating_sub(compressed);
    let avail = total_bytes.saturating_sub(used);
    // Clamp standby/system cache to available bytes so segments never exceed total memory.
    let cache = cache_bytes.min(total_bytes);
    let cache_in_avail = cache.min(avail);
    let total_f = total_bytes as f32;
    let active_used_ratio = (active_used as f32 / total_f).clamp(0.0, 1.0);
    let compressed_ratio = (compressed as f32 / total_f).clamp(0.0, 1.0 - active_used_ratio);
    let cache_ratio = (cache_in_avail as f32 / total_f)
        .clamp(0.0, (1.0 - active_used_ratio - compressed_ratio).max(0.0));
    MemoryCompositionLayout {
        active_used_bytes: active_used,
        compressed_bytes: compressed,
        cache_bytes: cache,
        avail_bytes: avail,
        active_used_ratio,
        compressed_ratio,
        cache_ratio,
    }
}

fn memory_bar_segments(bar: Rect, ratios: [f32; 3]) -> [Rect; 3] {
    let mut ratio = 0.0_f32;
    let mut end = 0.0_f32;
    let mut has_prev = false;
    ratios.map(|part| {
        let start = end;
        ratio = (ratio + part.max(0.0)).min(1.0);
        end = (bar.w * ratio).round().min(bar.w);
        let raw_w = (end - start).max(0.0);
        let gap = if has_prev && raw_w > 0.0 {
            raw_w.min(2.0)
        } else {
            0.0
        };
        let w = (raw_w - gap).max(0.0);
        if raw_w > 0.0 {
            has_prev = true;
        }
        Rect::new(bar.x + start + gap, bar.y, w, bar.h)
    })
}

/// Shared geometry for painting and hover hits; gaps are not interactive.
#[derive(Default)]
pub(crate) struct CpuGrid {
    rect: Rect,
    cols: usize,
    rows: usize,
    count: usize,
}

impl CpuGrid {
    fn new(rect: Rect, count: usize) -> Self {
        let mut cols = 1;
        let mut best = f32::MAX;
        let max_cols = if rect.w >= rect.h && count <= 16 {
            count.min(4)
        } else {
            count
        };
        for candidate in 1..=max_cols {
            let rows = count.div_ceil(candidate);
            let aspect = rect.w.max(1.0) * rows as f32 / (rect.h.max(1.0) * candidate as f32 * 1.6);
            let score = aspect + aspect.recip() - 2.0
                + (candidate * rows - count) as f32 / count as f32 * 3.0;
            if score < best {
                best = score;
                cols = candidate;
            }
        }
        Self {
            rect,
            cols,
            rows: count.div_ceil(cols).max(1),
            count,
        }
    }

    #[inline(never)]
    fn cell(&self, index: usize) -> Rect {
        let w = self.rect.w / self.cols as f32;
        let h = self.rect.h / self.rows as f32;
        let gap = 6.0_f32.min(w.min(h) * 0.15);
        Rect::new(
            self.rect.x + (index % self.cols) as f32 * w,
            self.rect.y + (index / self.cols) as f32 * h,
            (w - gap).max(0.0),
            (h - gap).max(0.0),
        )
    }

    #[inline(never)]
    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<usize> {
        if self.count == 0 || !self.rect.contains(x, y) {
            return None;
        }
        let col = ((x - self.rect.x) / self.rect.w * self.cols as f32) as usize;
        let row = ((y - self.rect.y) / self.rect.h * self.rows as f32) as usize;
        let index = row * self.cols + col;
        (col < self.cols && index < self.count && self.cell(index).contains(x, y)).then_some(index)
    }
}

fn cpu_isa_label() -> &'static str {
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx512f") {
            "x86_64 · AVX-512 · AVX2"
        } else if std::arch::is_x86_feature_detected!("avx2") {
            "x86_64 · AVX2 · SSE4.2"
        } else {
            "x86_64 · SSE4.2"
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        "ARM64 · NEON"
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        "x86"
    }
}

#[inline(never)]
fn fmt_pct0(v: f64) -> String {
    format!("{:.0}%", Fixed::new(v))
}

#[inline(never)]
fn fmt_pct1(v: f64) -> String {
    format!("{:.1}%", Fixed::new(v))
}

#[inline(never)]
fn fmt_mem_pair(a: u64, b: u64, unit: ByteUnit) -> String {
    let mut s = format_mem_unit(a, unit);
    s.push_str(" / ");
    write_mem_unit(&mut s, b, unit);
    s
}

#[inline(never)]
fn fmt_prefixed(prefix: &str, name: &str) -> String {
    let mut s = String::with_capacity(prefix.len() + name.len());
    s.push_str(prefix);
    s.push_str(name);
    s
}

#[inline(never)]
fn fmt_count(n: usize, suffix: &str) -> String {
    let mut s = String::new();
    let _ = write!(s, "{n}{suffix}");
    s
}

#[inline(never)]
fn empty_stats(labels: [&'static str; 4]) -> [(&'static str, String); 4] {
    [
        (labels[0], "—".to_owned()),
        (labels[1], "—".to_owned()),
        (labels[2], "—".to_owned()),
        (labels[3], "—".to_owned()),
    ]
}

fn recent_plot(plot: Rect, samples: usize) -> Rect {
    let w = plot.w * samples.saturating_sub(1) as f32 / 59.0;
    Rect::new(plot.x + plot.w - w, plot.y, w, plot.h)
}

impl VeltUi {
    #[inline(never)]
    fn draw_perf_heading(
        &mut self,
        r: Rect,
        title: &str,
        subtitle: &str,
        value: &str,
        value_w: f32,
    ) {
        let t = self.theme;
        let mkind = match self.active_metric {
            PerfMetric::Cpu => MetricKind::Cpu,
            PerfMetric::Memory => MetricKind::Memory,
            PerfMetric::Disk => MetricKind::Disk,
            PerfMetric::Network => MetricKind::Network,
            PerfMetric::Gpu => MetricKind::Gpu,
            PerfMetric::Npu => MetricKind::Npu,
            PerfMetric::History => MetricKind::History,
        };
        let metric_col = t.metric_color(mkind);
        let eff_val_w = value_w.max(150.0).min(r.w * 0.42);
        let title_w = (r.w - eff_val_w - 16.0).max(0.0);
        self.painter.draw_text(
            title,
            Rect::new(r.x, r.y + 8.0, title_w, 28.0),
            FontStyle::Headline,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            subtitle,
            Rect::new(r.x, r.y + 38.0, title_w, 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.draw_rolling_text(
            7,
            value,
            Rect::new(r.x + r.w - eff_val_w, r.y + 4.0, eff_val_w, 44.0),
            FontStyle::HeroFigure,
            TextAlign::Right,
            &metric_col,
        );
    }

    #[inline(never)]
    fn draw_selector_pill(&mut self, rect: Rect, label: &str, active: bool, action: UiAction) {
        let t = self.theme;
        let hovered = !self.any_overlay_open() && rect.contains(self.hover_pos.0, self.hover_pos.1);
        if active {
            self.painter.fill_rounded_rect(rect, 6.0, &t.accent);
        } else {
            widgets::draw_card_frame(
                &self.painter,
                rect,
                6.0,
                if hovered { t.hover } else { t.surface },
                if hovered { t.border_strong } else { t.border },
            );
        }
        self.painter.draw_text(
            label,
            Rect::new(rect.x + 8.0, rect.y, (rect.w - 16.0).max(12.0), rect.h),
            FontStyle::Small,
            TextAlign::Center,
            &if active { t.accent_inv } else { t.text_2 },
        );
        self.push_hit(rect, action);
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn draw_selector_pill_auto(
        &mut self,
        pill_x: &mut f32,
        y: f32,
        limit: f32,
        label: &str,
        min_w: f32,
        max_w: f32,
        active: bool,
        action: UiAction,
    ) -> bool {
        let w =
            (self.painter.measure_text_width(label, FontStyle::Small) + 20.0).clamp(min_w, max_w);
        if *pill_x + w > limit {
            return false;
        }
        self.draw_selector_pill(Rect::new(*pill_x, y, w, 28.0), label, active, action);
        *pill_x += w + 6.0;
        true
    }

    #[inline(never)]
    fn draw_cpu_graphs(&mut self, chart: Rect, state: &AppState) {
        let t = self.theme;
        let cores = &state.per_core_cpu_history;
        let sel = if cores.is_empty() {
            0
        } else {
            self.selected_cpu_core.min(cores.len() - 1)
        };
        let hdr_left = if cores.is_empty() {
            velt_core::i18n::strings()
                .ui_performance
                .logical_cpu_pending
        } else {
            format_text(
                &mut self.fmt_buf,
                format_args!(
                    "{}{}",
                    cores.len(),
                    velt_core::i18n::strings()
                        .ui_performance
                        .logical_cpu_matrix_suffix
                ),
            )
        };
        self.painter.draw_text(
            hdr_left,
            Rect::new(chart.x, chart.y + 4.0, (chart.w - 160.0).max(60.0), 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        if !cores.is_empty() {
            let sel_txt = format_text(
                &mut self.fmt_buf,
                format_args!(
                    "{} {sel} · {:.0}%",
                    velt_core::i18n::strings()
                        .ui_performance
                        .selected_cpu_prefix,
                    Fixed::new(cores[sel].latest())
                ),
            );
            self.painter.draw_text(
                sel_txt,
                Rect::new(chart.x + chart.w - 150.0, chart.y + 4.0, 150.0, 18.0),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_1,
            );
        }
        self.cpu_grid = CpuGrid::new(
            Rect::new(
                chart.x,
                chart.y + 26.0,
                chart.w.max(0.0),
                (chart.h - 28.0).max(0.0),
            ),
            cores.len(),
        );
        let stroke = t.metric_color(MetricKind::Cpu);
        let fill = fade_color(
            stroke,
            if t.mode == ThemeMode::Dark {
                0.15
            } else {
                0.09
            },
        );
        let transparent = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        let mut values = [0.0; 60];
        let overlay = self.any_overlay_open();
        let soft_cell_bg = fade_color(
            t.ink,
            if t.mode == ThemeMode::Dark {
                0.05
            } else {
                0.032
            },
        );
        let hover_cell_bg = fade_color(
            t.ink,
            if t.mode == ThemeMode::Dark {
                0.085
            } else {
                0.055
            },
        );
        for (index, history) in cores.iter().enumerate() {
            let cell = self.cpu_grid.cell(index);
            let is_sel = index == sel;
            let hovered = !overlay && cell.contains(self.hover_pos.0, self.hover_pos.1);
            if is_sel {
                self.painter.fill_rounded_rect(cell, 8.0, &t.surface);
                self.painter
                    .stroke_rounded_rect(cell, 8.0, 1.2, &fade_color(t.ink, 0.35));
            } else {
                self.painter.fill_rounded_rect(
                    cell,
                    8.0,
                    if hovered {
                        &hover_cell_bg
                    } else {
                        &soft_cell_bg
                    },
                );
            }
            let lbl = format_text(&mut self.fmt_buf, format_args!("CPU {index}"));
            self.painter.draw_text(
                lbl,
                Rect::new(cell.x + 8.0, cell.y + 5.0, (cell.w * 0.55).max(32.0), 15.0),
                FontStyle::SmallMono,
                TextAlign::Left,
                &if is_sel { t.text_1 } else { t.text_3 },
            );
            let pct_lbl = format_text(
                &mut self.fmt_buf,
                format_args!("{:.0}%", Fixed::new(history.latest())),
            );
            self.painter.draw_text(
                pct_lbl,
                Rect::new(
                    cell.x + cell.w * 0.5,
                    cell.y + 5.0,
                    (cell.w * 0.5 - 8.0).max(24.0),
                    15.0,
                ),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_1,
            );
            let spark_r = Rect::new(
                cell.x + 6.0,
                cell.y + 22.0,
                (cell.w - 12.0).max(8.0),
                (cell.h - 27.0).max(8.0),
            );
            let slice = history.copy_values(&mut values);
            let peak = slice.iter().copied().fold(0.0_f32, f32::max);
            let adaptive_max = (peak * 1.35).clamp(32.0, 100.0);
            self.painter.draw_area_chart(
                index + 3,
                state.view_rev,
                spark_r,
                slice,
                adaptive_max,
                ChartColors {
                    stroke,
                    fill,
                    grid: transparent,
                },
            );
            self.push_hit(cell, UiAction::SelectCpuCore(index));
        }
        if cores.is_empty() {
            self.painter.draw_text(
                velt_core::i18n::strings().ui_performance.waiting_cpu_sample,
                chart,
                FontStyle::Small,
                TextAlign::Center,
                &t.text_3,
            );
        }
    }

    /// Draws the horizontal Performance resource tab strip matching `Performance.tsx` (`role="tablist"`):
    /// soft sliding `bg-fill` Glider pill (no heavy card border), big live figure + MiniWave on top,
    /// resource name + muted hardware model below.
    fn draw_perf_resource_tabs(
        &mut self,
        strip_r: Rect,
        cards: &[(PerfMetric, &'static str, String, String)],
        state: &AppState,
    ) {
        let t = self.theme;
        let card_count = cards.len();
        if card_count == 0 {
            return;
        }
        let mut spark_buf = [0.0f32; 60];
        use super::metrics::{Reading, metric_cell};
        let pad_x = if strip_r.w < 760.0 { 8.0 } else { 20.0 };
        let strip = Rect::new(
            strip_r.x + pad_x,
            strip_r.y + 4.0,
            strip_r.w - 2.0 * pad_x,
            strip_r.h - 8.0,
        );
        let active_rect = cards
            .iter()
            .position(|c| c.0 == self.active_metric)
            .map(|i| metric_cell(strip, card_count, i as f32));
        if let Some(ar) = active_rect {
            self.perf_glider_target = (ar.x, ar.w);
            if self.perf_glider_x.is_none() {
                self.perf_glider_x = Some(ar.x);
                self.perf_glider_w = Some(ar.w);
            }
            let gx = self.perf_glider_x.unwrap_or(ar.x);
            let gw = self.perf_glider_w.unwrap_or(ar.w);
            let glider_r = Rect::new(gx, ar.y, gw, ar.h);
            self.painter.fill_rounded_rect(
                glider_r,
                12.0,
                &fade_color(
                    t.ink,
                    if t.mode == ThemeMode::Dark {
                        0.08
                    } else {
                        0.05
                    },
                ),
            );
        }

        for (i, (metric, title, val, sub)) in cards.iter().enumerate() {
            let cr = metric_cell(strip, card_count, i as f32);
            let active = self.active_metric == *metric;
            let hovered = !self.any_overlay_open()
                && !self.col_menu_open
                && cr.contains(self.hover_pos.0, self.hover_pos.1);
            if !active && hovered {
                self.painter
                    .fill_rounded_rect(cr, 12.0, &fade_color(t.ink, 0.035));
            }
            if cr.w >= 88.0 && cr.h >= 44.0 {
                let (vals, max_v) = match metric {
                    PerfMetric::Cpu => (state.cpu_history.copy_values(&mut spark_buf), 100.0),
                    PerfMetric::Memory => (state.mem_history.copy_values(&mut spark_buf), 100.0),
                    PerfMetric::Disk => (state.disk_history.copy_values(&mut spark_buf), 50.0),
                    PerfMetric::Network => {
                        let values = if let Some(history) = state.active_net_history() {
                            let mut tx = [0.0; 60];
                            let len = history.rx.copy_values(&mut spark_buf).len();
                            for (rx, tx) in
                                spark_buf.iter_mut().zip(history.tx.copy_values(&mut tx))
                            {
                                *rx += tx;
                            }
                            &spark_buf[..len]
                        } else {
                            &[][..]
                        };
                        let peak = values.iter().copied().fold(0.0_f32, f32::max);
                        (values, network_chart_max(peak))
                    }
                    PerfMetric::Gpu => (
                        state.active_gpu_history().copy_values(&mut spark_buf),
                        100.0,
                    ),
                    PerfMetric::Npu => (
                        state.active_npu_history().copy_values(&mut spark_buf),
                        100.0,
                    ),
                    PerfMetric::History => (&[][..], 100.0),
                };
                let floor = match metric {
                    PerfMetric::Memory => 100.0,
                    PerfMetric::Network => max_v.max(0.1),
                    _ => 20.0,
                };
                self.draw_reading(
                    i,
                    cr,
                    Reading {
                        label: title,
                        value: val,
                        detail: sub,
                        history: vals,
                        floor,
                    },
                    active || hovered,
                    false,
                );
            } else {
                self.painter.draw_text(
                    title,
                    Rect::new(cr.x + 4.0, cr.y, cr.w - 8.0, cr.h),
                    if active {
                        FontStyle::BodyMedium
                    } else {
                        FontStyle::Small
                    },
                    TextAlign::Center,
                    &if active { t.text_1 } else { t.text_2 },
                );
            }
            self.push_hit(cr, UiAction::SelectMetric(*metric));
        }
    }

    /// Draws the vertical rounded pill logical-processor bars matching `Performance.tsx` (`Cores`):
    /// split into 2 CCD groups when >= 8 cores, busiest core highlighted in `t.accent` (`--peak`),
    /// interactive hover highlights core and updates the header aside readout.
    fn draw_perf_cpu_cores_bars(&mut self, r: Rect, state: &AppState) -> f32 {
        let t = self.theme;
        let is_en = velt_core::i18n::is_en();
        let s = state.latest.as_ref().map(|x| &x.summary);
        let cores_slice: &[f32] = s.map_or(&[], |x| x.per_core_cpu.as_slice());
        let n_cores = cores_slice
            .len()
            .max(s.map_or(0, |x| x.logical_cpus as usize))
            .clamp(1, 64);

        let mut core_vals = [0.0f32; 64];
        let base_cpu = s.and_then(|x| x.cpu_rate()).unwrap_or(0.0);
        for (i, slot) in core_vals[..n_cores].iter_mut().enumerate() {
            *slot = cores_slice
                .get(i)
                .copied()
                .unwrap_or(base_cpu)
                .clamp(0.0, 100.0);
            self.core_vals_targets[i] = *slot;
        }
        if !self.core_vals_initialized {
            self.anim_core_vals = self.core_vals_targets;
            self.core_vals_initialized = true;
        }
        let top_idx = core_vals[..n_cores]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(i, _)| i);

        let bars_y = r.y + 26.0;
        let bars_h = 92.0;
        let two_groups = n_cores >= 8;
        let half = if two_groups { n_cores / 2 } else { n_cores };
        let group_gap = if two_groups {
            (r.w * 0.04).clamp(16.0, 34.0)
        } else {
            0.0
        };
        let group_w = if two_groups {
            (r.w - group_gap) * 0.5
        } else {
            r.w
        };

        // Detect hovered core bar
        let mut hovered_core: Option<usize> = None;
        if !self.any_overlay_open()
            && !self.col_menu_open
            && self.hover_pos.1 >= bars_y
            && self.hover_pos.1 <= bars_y + bars_h
        {
            for g in 0..if two_groups { 2 } else { 1 } {
                let gx = r.x + g as f32 * (group_w + group_gap);
                let start = g * half;
                let end = if g == 0 { half } else { n_cores };
                let count = (end - start).max(1);
                if self.hover_pos.0 >= gx && self.hover_pos.0 <= gx + group_w {
                    let slot =
                        (((self.hover_pos.0 - gx) / group_w) * count as f32).floor() as usize;
                    hovered_core = Some((start + slot.min(count - 1)).min(n_cores - 1));
                }
            }
        }

        // Section title left + busiest/hovered core aside right
        let show_idx = hovered_core.unwrap_or(top_idx);
        let show_pct = core_vals[show_idx];
        let base_ghz = s.map_or(0.0, |x| x.cpu_mhz as f64 / 1000.0);
        let sec_title = if is_en {
            format_text(
                &mut self.fmt_buf,
                format_args!("{n_cores} logical processors"),
            )
        } else {
            format_text(&mut self.fmt_buf, format_args!("{n_cores} 个逻辑处理器"))
        };
        self.painter.draw_text(
            sec_title,
            Rect::new(r.x, r.y, r.w * 0.45, 20.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        let aside_txt = if hovered_core.is_some() {
            if base_ghz > 0.0 {
                format_text(
                    &mut self.label_buf,
                    format_args!(
                        "CPU {show_idx}  {:.0}%  {:.2} GHz",
                        Fixed::new(show_pct),
                        Fixed::new(base_ghz)
                    ),
                )
            } else {
                format_text(
                    &mut self.label_buf,
                    format_args!("CPU {show_idx}  {:.0}%", Fixed::new(show_pct)),
                )
            }
        } else if is_en {
            if base_ghz > 0.0 {
                format_text(
                    &mut self.label_buf,
                    format_args!(
                        "Busiest: CPU {show_idx}  {:.0}%  {:.2} GHz",
                        Fixed::new(show_pct),
                        Fixed::new(base_ghz)
                    ),
                )
            } else {
                format_text(
                    &mut self.label_buf,
                    format_args!("Busiest: CPU {show_idx}  {:.0}%", Fixed::new(show_pct)),
                )
            }
        } else if base_ghz > 0.0 {
            format_text(
                &mut self.label_buf,
                format_args!(
                    "最忙的是 CPU {show_idx}  {:.0}%  {:.2} GHz",
                    Fixed::new(show_pct),
                    Fixed::new(base_ghz)
                ),
            )
        } else {
            format_text(
                &mut self.label_buf,
                format_args!("最忙的是 CPU {show_idx}  {:.0}%", Fixed::new(show_pct)),
            )
        };
        self.painter.draw_text(
            aside_txt,
            Rect::new(r.x + r.w * 0.42, r.y, r.w * 0.58, 20.0),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_2,
        );

        let track_col = fade_color(
            t.ink,
            if t.mode == ThemeMode::Dark {
                0.08
            } else {
                0.065
            },
        );
        for g in 0..if two_groups { 2 } else { 1 } {
            let gx = r.x + g as f32 * (group_w + group_gap);
            let start = g * half;
            let end = if g == 0 { half } else { n_cores };
            let count = (end - start).max(1);
            let slot_w = group_w / count as f32;
            let pill_w = (slot_w * 0.48).clamp(4.0, 14.0);
            let rad = pill_w * 0.5;
            for j in 0..count {
                let idx = start + j;
                let px = (gx + j as f32 * slot_w + (slot_w - pill_w) * 0.5).round();
                let track_r = Rect::new(px, bars_y, pill_w, bars_h);
                self.painter.fill_rounded_rect(track_r, rad, &track_col);
                let anim_v = self.anim_core_vals[idx].clamp(0.0, 100.0);
                let frac = (anim_v / 100.0).clamp(0.12, 1.0);
                let fh = (bars_h * frac).max(pill_w);
                let fill_r = Rect::new(px, bars_y + bars_h - fh, pill_w, fh);
                let fill_col = if idx == top_idx {
                    t.accent
                } else if hovered_core == Some(idx) {
                    t.ink
                } else if hovered_core.is_some() {
                    fade_color(t.ink, 0.35)
                } else {
                    fade_color(t.ink, 0.78)
                };
                self.painter.fill_rounded_rect(fill_r, rad, &fill_col);
            }
            if two_groups {
                let ccd_lbl = if is_en {
                    format_text(
                        &mut self.fmt_buf,
                        format_args!("CCD {g}, logical {start}–{}", end.saturating_sub(1)),
                    )
                } else {
                    format_text(
                        &mut self.fmt_buf,
                        format_args!("CCD {g}，逻辑核 {start}–{}", end.saturating_sub(1)),
                    )
                };
                self.painter.draw_text(
                    ccd_lbl,
                    Rect::new(gx, bars_y + bars_h + 6.0, group_w, 16.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
            }
        }
        (bars_y - r.y) + bars_h + if two_groups { 28.0 } else { 12.0 }
    }

    /// Draws the right-hand "Top users" (`Users5`) top-6 process consumer list matching `Performance.tsx`.
    /// Zero Rust heap allocations: uses a fixed 6-slot stack array.
    fn draw_perf_top_users(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        let is_en = velt_core::i18n::is_en();
        self.painter.draw_text(
            if is_en { "Who's using it" } else { "谁在用" },
            Rect::new(r.x, r.y, r.w, 20.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        let Some(snap) = state.latest.as_ref() else {
            return;
        };

        // Top-6 stack insertion sort (zero heap allocations)
        let mut top: [(usize, f64); 6] = [(usize::MAX, -1.0); 6];
        let mut count = 0usize;
        for (idx, p) in snap.processes.iter().enumerate() {
            if p.pid <= 4 {
                continue;
            }
            let score = match self.active_metric {
                PerfMetric::Cpu => p.cpu_percent as f64,
                PerfMetric::Memory => p.private_working_set as f64,
                PerfMetric::Disk => p.disk_bytes_per_sec as f64,
                PerfMetric::Network => p.net_bps as f64,
                PerfMetric::Gpu => p.gpu_percent as f64,
                _ => p.cpu_percent as f64,
            };
            if count == 6 && score <= top[5].1 {
                continue;
            }
            let mut pos = count.min(5);
            if count < 6 {
                count += 1;
            }
            while pos > 0 && score > top[pos - 1].1 {
                top[pos] = top[pos - 1];
                pos -= 1;
            }
            top[pos] = (idx, score);
        }
        let max_v = if count > 0 { top[0].1.max(0.001) } else { 1.0 };
        for (rank, slot) in top.iter().enumerate() {
            self.perf_user_bar_targets[rank] = if rank < count {
                (slot.1 / max_v).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
        }
        if !self.perf_user_bars_initialized {
            self.anim_perf_user_bars = self.perf_user_bar_targets;
            self.perf_user_bars_initialized = true;
        }
        let row_h = 34.0;
        let mut y = r.y + 26.0;
        for (rank, &(p_idx, score)) in top.iter().enumerate().take(count) {
            if y + row_h > r.y + r.h + 4.0 {
                break;
            }
            let p = &snap.processes[p_idx];
            let rr = Rect::new(r.x - 6.0, y, r.w + 12.0, row_h);
            let hov = !self.any_overlay_open()
                && !self.col_menu_open
                && rr.contains(self.hover_pos.0, self.hover_pos.1);
            if hov {
                self.painter
                    .fill_rounded_rect(rr, 8.0, &fade_color(t.ink, 0.05));
            }
            let icon_r = Rect::new(r.x, y + 6.0, 16.0, 16.0);
            self.draw_process_icon(p.exe_path.as_ref(), icon_r);

            let val_w = 78.0;
            let name_x = r.x + 24.0;
            let name_w = (r.w - 24.0 - val_w - 6.0).max(40.0);
            let display_name = if !p.file_description.is_empty() {
                p.file_description.as_ref()
            } else {
                p.name.as_str()
            };
            self.painter.draw_text(
                display_name,
                Rect::new(name_x, y + 4.0, name_w, 18.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_1,
            );

            let val_str = match self.active_metric {
                PerfMetric::Cpu => format_text(
                    &mut self.fmt_buf,
                    format_args!("{:.1}%", Fixed::new(p.cpu_percent)),
                ),
                PerfMetric::Memory => {
                    format_mem_unit_into(&mut self.fmt_buf, p.private_working_set, self.byte_unit)
                }
                PerfMetric::Disk => {
                    format_rate_unit_into(&mut self.fmt_buf, p.disk_bytes_per_sec, self.byte_unit)
                }
                PerfMetric::Network => {
                    format_rate_unit_into(&mut self.fmt_buf, p.net_bps, self.byte_unit)
                }
                PerfMetric::Gpu => format_text(
                    &mut self.fmt_buf,
                    format_args!("{:.1}%", Fixed::new(p.gpu_percent)),
                ),
                _ => format_text(
                    &mut self.fmt_buf,
                    format_args!("{:.1}%", Fixed::new(p.cpu_percent)),
                ),
            };
            let is_peak = rank == 0 && score > 0.05;
            self.painter.draw_text(
                val_str,
                Rect::new(r.x + r.w - val_w, y + 4.0, val_w, 18.0),
                FontStyle::SmallMono,
                TextAlign::Right,
                &if is_peak { t.accent } else { t.text_2 },
            );

            // Slim 2.5px animated load bar underneath (matching Performance.tsx Users5)
            let bar_r = Rect::new(name_x, y + 26.0, (r.w - 24.0).max(20.0), 2.5);
            self.painter
                .fill_rounded_rect(bar_r, 1.25, &fade_color(t.ink, 0.06));
            let frac = self.anim_perf_user_bars[rank].clamp(0.0, 1.0);
            if frac > 0.01 {
                self.painter.fill_rounded_rect(
                    Rect::new(bar_r.x, bar_r.y, (bar_r.w * frac).max(3.0), bar_r.h),
                    1.25,
                    &if is_peak {
                        t.accent
                    } else {
                        fade_color(t.ink, 0.45)
                    },
                );
            }
            self.push_hit(rr, UiAction::OpenProInspectorPid(p.pid));
            y += row_h + 2.0;
        }
    }

    #[inline(never)]
    pub(crate) fn draw_performance_tab(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        let has_npu = state
            .latest
            .as_ref()
            .is_some_and(|s| !s.summary.npus.is_empty());
        if !has_npu && self.active_metric == PerfMetric::Npu {
            self.active_metric = PerfMetric::Cpu;
        }

        let text_key = (
            state.view_rev,
            self.active_metric,
            self.history_window_7d,
            self.history_points.len(),
            self.sample_interval_ms,
            self.byte_unit,
        );
        let text_changed = self.perf_text_key != Some(text_key);
        if text_changed {
            let (cpu_v, cpu_sub, mem_v, mem_sub, dsk_v, net_v, net_sub, gpu_v, gpu_sub) =
                if let Some(snap) = &state.latest {
                    let s = &snap.summary;
                    let gpu_v = if s.telemetry_pending || s.gpu_pending {
                        velt_core::i18n::strings()
                            .ui_performance
                            .pending_sample
                            .to_owned()
                    } else if s.gpu_name.is_empty() {
                        "—".to_owned()
                    } else {
                        fmt_pct0(s.gpu_utilization_percent as f64)
                    };
                    let gpu_sub = if s.telemetry_pending || (s.gpu_pending && s.gpu_name.is_empty())
                    {
                        velt_core::i18n::strings()
                            .ui_performance
                            .initializing
                            .to_owned()
                    } else if s.gpu_name.is_empty() {
                        velt_core::i18n::strings()
                            .ui_performance
                            .no_discrete_gpu
                            .to_owned()
                    } else {
                        s.gpu_name.clone()
                    };
                    (
                        s.cpu_rate().map_or_else(
                            || {
                                velt_core::i18n::strings()
                                    .ui_performance
                                    .pending_sample
                                    .to_owned()
                            },
                            |cpu| fmt_pct0(cpu as f64),
                        ),
                        if !s.cpu_name.is_empty() {
                            s.cpu_name.clone()
                        } else {
                            let p = &velt_core::i18n::strings().ui_performance;
                            format!("{}{}", s.logical_cpus, p.cores_suffix)
                        },
                        format_mem_unit(s.memory_used_bytes, self.byte_unit),
                        format_mem_unit(s.memory_total_bytes, self.byte_unit),
                        if s.disk_throughput_available {
                            format_rate_unit(s.disk_total_bytes_per_sec, self.byte_unit)
                        } else {
                            "—".to_owned()
                        },
                        missing_network(state).map_or_else(
                            || {
                                format_rate_mbs(
                                    state
                                        .active_net_history()
                                        .map_or(0.0, |h| (h.rx.latest() + h.tx.latest()) as f64),
                                    self.byte_unit,
                                    1,
                                )
                            },
                            str::to_owned,
                        ),
                        if let Some(adapter) = state.active_net_adapter() {
                            adapter.name.clone()
                        } else if state.selected_net_adapter.is_some() {
                            velt_core::i18n::strings()
                                .ui_performance
                                .net_selected_disconnected
                                .to_owned()
                        } else {
                            velt_core::i18n::strings()
                                .ui_performance
                                .net_all_active
                                .to_owned()
                        },
                        gpu_v,
                        gpu_sub,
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
                        "—".to_owned(),
                        "—".to_owned(),
                    )
                };

            let p = &velt_core::i18n::strings().ui_performance;
            let hist_sub = if self.history_points.is_empty() {
                p.history_every_60s.to_owned()
            } else {
                fmt_count(self.history_points.len(), p.history_points_suffix)
            };
            let hist_card = (
                PerfMetric::History,
                p.nav_history,
                if self.history_window_7d {
                    velt_core::i18n::strings().ui_history.win_7d.to_owned()
                } else {
                    velt_core::i18n::strings().ui_history.win_24h.to_owned()
                },
                hist_sub,
            );
            // Hardware resource strip matches `Performance.tsx` (CPU, Memory, Disk, Network, GPU,
            // plus NPU when present); 24h History lives in the top-right `RangeSwitch` pill.
            let (sixth_card, card_count) = if has_npu {
                let npu = state
                    .latest
                    .as_ref()
                    .and_then(|s| state.active_npu(&s.summary));
                let value = npu.map_or_else(
                    || "0%".to_owned(),
                    |n| fmt_pct0(n.utilization_percent as f64),
                );
                let subtitle = npu.map_or_else(String::new, |n| n.name.clone());
                ((PerfMetric::Npu, "NPU", value, subtitle), 6)
            } else {
                (hist_card.clone(), 5)
            };
            self.perf_cards = Some((
                [
                    (PerfMetric::Cpu, "CPU", cpu_v, cpu_sub),
                    (PerfMetric::Memory, p.nav_memory, mem_v, mem_sub),
                    (
                        PerfMetric::Disk,
                        p.nav_disk,
                        dsk_v,
                        p.disk_total_sub.to_owned(),
                    ),
                    (PerfMetric::Network, p.nav_network, net_v, net_sub),
                    (PerfMetric::Gpu, "GPU", gpu_v, gpu_sub),
                    sixth_card,
                    hist_card,
                ],
                card_count,
            ));
        }
        let Some((cards, card_count)) = self.perf_cards.take() else {
            return;
        };
        self.perf_nav_scroll.viewport = Rect::default();
        self.perf_nav_scroll.content_h = 0.0;
        self.perf_nav_scroll.offset = 0.0;
        self.perf_nav_scroll.target = 0.0;
        self.perf_nav_scroll.thumb = Rect::default();

        let px = r.x + 26.0;
        let pw = (r.w - 52.0).max(120.0);

        if self.active_metric == PerfMetric::History {
            let strip_h = if self.perf_compact { 0.0 } else { 56.0 };
            if !self.perf_compact {
                let strip_r = Rect::new(r.x, r.y + 4.0, r.w, strip_h);
                self.draw_perf_resource_tabs(strip_r, &cards[..card_count], state);
            }
            self.perf_cards = Some((cards, card_count));
            self.perf_text_key = Some(text_key);
            let hist_r = Rect::new(
                r.x,
                r.y + strip_h + 8.0,
                r.w,
                (r.h - strip_h - 8.0).max(120.0),
            );
            self.draw_history_panel(hist_r, px, pw, state);
            return;
        }
        let cpu_controls_wrap = self.active_metric == PerfMetric::Cpu && pw < 360.0;
        if text_changed {
            let mut series_buf = [0.0; 60];
            let (title, big_val, _, max_val, stats) = match self.active_metric {
                PerfMetric::Cpu => {
                    let vals = state.cpu_history.copy_values(&mut series_buf);
                    let s = state.latest.as_ref().map(|x| &x.summary);
                    let title = s
                        .map(|x| {
                            let count = (x.logical_cpus as usize).max(x.per_core_cpu.len());
                            if count > 0 {
                                format!(
                                    "{} · {count}{}",
                                    x.cpu_name,
                                    velt_core::i18n::strings()
                                        .ui_performance
                                        .logical_cores_suffix
                                )
                            } else {
                                x.cpu_name.clone()
                            }
                        })
                        .unwrap_or_else(|| {
                            velt_core::i18n::strings()
                                .ui_performance
                                .collecting_cpu_info
                                .to_owned()
                        });
                    let big = s
                        .and_then(|x| x.cpu_rate())
                        .map(|cpu| fmt_pct1(cpu as f64))
                        .unwrap_or_else(|| {
                            velt_core::i18n::strings()
                                .ui_performance
                                .pending_sample
                                .to_owned()
                        });
                    let stats = if let Some(x) = s {
                        let p = &velt_core::i18n::strings().ui_performance;
                        let freq_val = if x.cpu_mhz == 0 {
                            "—".to_owned()
                        } else if x.cpu_mhz_is_live {
                            format!("{:.2} GHz", Fixed::new(x.cpu_mhz as f64 / 1000.0))
                        } else {
                            format!(
                                "{}{:.2} GHz",
                                p.base_freq_prefix,
                                Fixed::new(x.cpu_mhz as f64 / 1000.0)
                            )
                        };
                        [
                            (p.stat_est_freq, freq_val),
                            (
                                p.stat_procs_threads,
                                format!("{} / {}", x.process_count, x.thread_count),
                            ),
                            (p.stat_handles, fmt_count(x.handle_count as usize, "")),
                            (p.stat_uptime, format_uptime(x.uptime_secs)),
                        ]
                    } else {
                        {
                            let p = &velt_core::i18n::strings().ui_performance;
                            empty_stats([
                                p.stat_est_freq,
                                p.stat_procs_threads,
                                p.stat_handles,
                                p.stat_uptime,
                            ])
                        }
                    };
                    (title, big, vals, 100.0, stats)
                }
                PerfMetric::Memory => {
                    let vals = state.mem_history.copy_values(&mut series_buf);
                    let s = state.latest.as_ref().map(|x| &x.summary);
                    let title = s
                        .map(|x| {
                            format!(
                                "{}{}",
                                velt_core::i18n::strings().ui_performance.mem_header_prefix,
                                format_mem_unit(x.memory_total_bytes, self.byte_unit)
                            )
                        })
                        .unwrap_or_else(|| {
                            velt_core::i18n::strings()
                                .ui_performance
                                .nav_memory
                                .to_owned()
                        });
                    let big = fmt_pct1(state.mem_history.latest() as f64);
                    let pool_str = if self.memory_overview.kernel_paged_bytes > 0
                        || self.memory_overview.kernel_nonpaged_bytes > 0
                    {
                        fmt_mem_pair(
                            self.memory_overview.kernel_paged_bytes,
                            self.memory_overview.kernel_nonpaged_bytes,
                            self.byte_unit,
                        )
                    } else {
                        "—".to_owned()
                    };
                    let stats = if let Some(x) = s {
                        [
                            (
                                velt_core::i18n::strings().ui_performance.stat_in_use,
                                format_mem_unit(x.memory_used_bytes, self.byte_unit),
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_available,
                                format_mem_unit(
                                    x.memory_total_bytes.saturating_sub(x.memory_used_bytes),
                                    self.byte_unit,
                                ),
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_committed,
                                fmt_mem_pair(
                                    x.memory_committed_bytes,
                                    x.memory_commit_limit_bytes,
                                    self.byte_unit,
                                ),
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_pools,
                                pool_str,
                            ),
                        ]
                    } else {
                        {
                            let p = &velt_core::i18n::strings().ui_performance;
                            empty_stats([
                                p.stat_in_use,
                                p.stat_available,
                                p.stat_committed,
                                p.stat_pools,
                            ])
                        }
                    };
                    (title, big, vals, 100.0, stats)
                }
                PerfMetric::Disk => {
                    let vals = state.active_disk_history().copy_values(&mut series_buf);
                    let peak = vals.iter().copied().fold(1.0_f32, f32::max);
                    let s = state.latest.as_ref().map(|x| &x.summary);
                    let active_disk = s.and_then(|x| state.active_disk(x));
                    let big = if let Some(d) = active_disk {
                        if d.throughput_available {
                            format_rate_unit(
                                d.read_bytes_per_sec.saturating_add(d.write_bytes_per_sec),
                                self.byte_unit,
                            )
                        } else {
                            "—".to_owned()
                        }
                    } else if let Some(s) = s.filter(|s| s.disk_throughput_available) {
                        format_rate_unit(s.disk_total_bytes_per_sec, self.byte_unit)
                    } else {
                        "—".to_owned()
                    };
                    let title = if let Some(d) = active_disk {
                        let p = &velt_core::i18n::strings().ui_performance;
                        if d.drive_letters != 0 {
                            velt_core::format_drive_letters(d.drive_letters, &mut self.label_buf);
                            let dev_num = d.device_number.unwrap_or(0);
                            format!("{}{dev_num} ({})", p.disk_header_prefix, self.label_buf)
                        } else {
                            fmt_prefixed(p.disk_header_prefix, &d.instance)
                        }
                    } else {
                        velt_core::i18n::strings()
                            .ui_performance
                            .disk_header_all
                            .to_owned()
                    };
                    let stats = if let Some(d) = active_disk {
                        [
                            (
                                velt_core::i18n::strings().ui_performance.stat_active_time,
                                if d.active_available {
                                    fmt_pct1(d.active_percent as f64)
                                } else {
                                    "—".to_owned()
                                },
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_read_speed,
                                if d.throughput_available {
                                    format_rate_unit(d.read_bytes_per_sec, self.byte_unit)
                                } else {
                                    "—".to_owned()
                                },
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_write_speed,
                                if d.throughput_available {
                                    format_rate_unit(d.write_bytes_per_sec, self.byte_unit)
                                } else {
                                    "—".to_owned()
                                },
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_total_io,
                                big.clone(),
                            ),
                        ]
                    } else if let Some(x) = s {
                        let (read_sum, write_sum) = x.disks.iter().fold((0u64, 0u64), |acc, d| {
                            (
                                acc.0.saturating_add(d.read_bytes_per_sec),
                                acc.1.saturating_add(d.write_bytes_per_sec),
                            )
                        });
                        let read_str = if !x.disk_throughput_available {
                            "—".to_owned()
                        } else {
                            format_rate_unit(read_sum, self.byte_unit)
                        };
                        let write_str = if !x.disk_throughput_available {
                            "—".to_owned()
                        } else {
                            format_rate_unit(write_sum, self.byte_unit)
                        };
                        [
                            (
                                velt_core::i18n::strings().ui_performance.stat_active_time,
                                if !x.disk_active_available {
                                    "—".to_owned()
                                } else {
                                    fmt_pct1(x.disk_active_percent as f64)
                                },
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_read_speed,
                                read_str,
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_write_speed,
                                write_str,
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_total_io,
                                big.clone(),
                            ),
                        ]
                    } else {
                        {
                            let p = &velt_core::i18n::strings().ui_performance;
                            empty_stats([
                                p.stat_active_time,
                                p.stat_read_speed,
                                p.stat_write_speed,
                                p.stat_total_io,
                            ])
                        }
                    };
                    (title, big, vals, (peak * 1.2).max(4.0), stats)
                }
                PerfMetric::Network => {
                    let history = state.active_net_history();
                    let vals = history.map_or(&[][..], |h| h.rx.copy_values(&mut series_buf));
                    let mut tx_buf = [0.0; 60];
                    let tx = history.map_or(&[][..], |h| h.tx.copy_values(&mut tx_buf));
                    let peak = vals.iter().chain(tx).copied().fold(0.0_f32, f32::max);
                    let s = state.latest.as_ref().map(|x| &x.summary);
                    let adapter = state.active_net_adapter();
                    let title = if let Some(a) = adapter {
                        fmt_prefixed(
                            velt_core::i18n::strings().ui_performance.net_header_prefix,
                            &a.name,
                        )
                    } else if state.selected_net_adapter.is_some() {
                        velt_core::i18n::strings()
                            .ui_performance
                            .net_header_disconnected
                            .to_owned()
                    } else {
                        velt_core::i18n::strings()
                            .ui_performance
                            .net_header_all
                            .to_owned()
                    };
                    let rx_latest = history.map_or(0.0, |h| h.rx.latest());
                    let tx_latest = history.map_or(0.0, |h| h.tx.latest());
                    let missing = missing_network(state);
                    let big = missing.map_or_else(
                        || format_rate_mbs((rx_latest + tx_latest) as f64, self.byte_unit, 1),
                        str::to_owned,
                    );
                    let port_cnt = state.latest.as_ref().map_or(0, |snap| snap.ports.len());
                    let stats = if let Some(x) = s {
                        let link_bps = adapter
                            .map(|a| a.link_speed_bps)
                            .unwrap_or(x.net_link_speed_bps);
                        [
                            (
                                velt_core::i18n::strings().ui_performance.stat_download,
                                missing.map_or_else(
                                    || format_rate_mbs(rx_latest as f64, self.byte_unit, 2),
                                    str::to_owned,
                                ),
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_upload,
                                missing.map_or_else(
                                    || format_rate_mbs(tx_latest as f64, self.byte_unit, 2),
                                    str::to_owned,
                                ),
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_link_speed,
                                missing.map_or_else(|| format_link_speed(link_bps), str::to_owned),
                            ),
                            (
                                velt_core::i18n::strings()
                                    .ui_performance
                                    .stat_listening_ports,
                                port_metric(x.port_status, port_cnt),
                            ),
                        ]
                    } else {
                        {
                            let p = &velt_core::i18n::strings().ui_performance;
                            empty_stats([
                                p.stat_download,
                                p.stat_upload,
                                p.stat_link_speed,
                                p.stat_listening_ports,
                            ])
                        }
                    };
                    (title, big, vals, network_chart_max(peak), stats)
                }
                PerfMetric::Gpu => {
                    let vals = state.active_gpu_history().copy_values(&mut series_buf);
                    let s = state.latest.as_ref().map(|x| &x.summary);
                    let active_gpu = s.and_then(|x| state.active_gpu(x));
                    let gpu_idx = active_gpu
                        .and_then(|g| {
                            s.and_then(|x| x.gpus.iter().position(|item| item.luid == g.luid))
                        })
                        .unwrap_or(0);
                    let title = if let Some(g) = active_gpu {
                        format!("GPU {gpu_idx} · {}", g.name)
                    } else if let Some(x) = s
                        && !x.gpu_name.is_empty()
                    {
                        fmt_prefixed("GPU 0 · ", &x.gpu_name)
                    } else if s.is_some_and(|x| x.telemetry_pending || x.gpu_pending) {
                        velt_core::i18n::strings()
                            .ui_performance
                            .initializing
                            .to_owned()
                    } else {
                        velt_core::i18n::strings()
                            .ui_performance
                            .gpu_none_detected
                            .to_owned()
                    };
                    let big = if s.is_some_and(|x| x.telemetry_pending || x.gpu_pending) {
                        velt_core::i18n::strings()
                            .ui_performance
                            .pending_sample
                            .to_owned()
                    } else if let Some(g) = active_gpu {
                        fmt_pct1(g.utilization_percent as f64)
                    } else if let Some(x) = s
                        && !x.gpu_name.is_empty()
                    {
                        fmt_pct1(x.gpu_utilization_percent as f64)
                    } else {
                        "—".to_owned()
                    };
                    let stats = if let Some(g) = active_gpu {
                        let vram_str = if g.vram_total_bytes > 0 {
                            fmt_mem_pair(g.vram_used_bytes, g.vram_total_bytes, self.byte_unit)
                        } else {
                            format_mem_unit(g.vram_used_bytes, self.byte_unit)
                        };
                        let shared_str = format_mem_unit(g.shared_vram_used_bytes, self.byte_unit);
                        #[cfg(feature = "plus")]
                        let (eff_temp, eff_power) = (
                            g.temp_celsius.or(self
                                .plus
                                .gpu_sensor
                                .temperature_celsius
                                .and_then(|t| u32::try_from(t).ok())),
                            g.power_watts.or(self.plus.gpu_sensor.power_watts),
                        );
                        #[cfg(not(feature = "plus"))]
                        let (eff_temp, eff_power) = (g.temp_celsius, g.power_watts);
                        let temp_str = match (eff_temp, eff_power) {
                            (Some(temp), Some(w)) => {
                                format!("{temp}°C · {w:.0}W", w = Fixed::new(w))
                            }
                            (Some(temp), None) => format!("{temp}°C"),
                            (None, Some(w)) => format!("{w:.0}W", w = Fixed::new(w)),
                            (None, None) => "—".to_owned(),
                        };
                        let engine_peak = g
                            .engine_3d
                            .max(g.engine_copy)
                            .max(g.engine_video_encode)
                            .max(g.engine_video_decode);
                        [
                            (
                                velt_core::i18n::strings()
                                    .ui_performance
                                    .stat_dedicated_vram,
                                vram_str,
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_shared_vram,
                                shared_str,
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_core_temp,
                                temp_str,
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_engine_peak,
                                fmt_pct1(engine_peak as f64),
                            ),
                        ]
                    } else if let Some(x) = s {
                        let vram_str = if x.gpu_vram_total_bytes > 0 {
                            fmt_mem_pair(
                                x.gpu_vram_used_bytes,
                                x.gpu_vram_total_bytes,
                                self.byte_unit,
                            )
                        } else {
                            "—".to_owned()
                        };
                        [
                            (
                                velt_core::i18n::strings()
                                    .ui_performance
                                    .stat_dedicated_vram,
                                vram_str,
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_shared_vram,
                                format_mem_unit(x.gpu_shared_vram_used_bytes, self.byte_unit),
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_core_temp,
                                "—".to_owned(),
                            ),
                            (
                                velt_core::i18n::strings().ui_performance.stat_engine_peak,
                                big.clone(),
                            ),
                        ]
                    } else {
                        {
                            let p = &velt_core::i18n::strings().ui_performance;
                            empty_stats([
                                p.stat_dedicated_vram,
                                p.stat_shared_vram,
                                p.stat_core_temp,
                                p.stat_engine_peak,
                            ])
                        }
                    };
                    (title, big, vals, 100.0, stats)
                }
                PerfMetric::Npu => {
                    let vals = state.active_npu_history().copy_values(&mut series_buf);
                    let s = state.latest.as_ref().map(|x| &x.summary);
                    let active_npu = s.and_then(|x| state.active_npu(x));
                    let npu_count = s.map_or(0, |x| x.npus.len());
                    let title = if let Some(n) = active_npu {
                        fmt_prefixed("NPU · ", &n.name)
                    } else {
                        "NPU".to_owned()
                    };
                    let util = active_npu.map_or(0.0, |n| n.utilization_percent);
                    let big = fmt_pct0(util as f64);
                    let peak = vals.iter().copied().fold(0.0_f32, f32::max);
                    let avg = if vals.is_empty() {
                        0.0
                    } else {
                        vals.iter().sum::<f32>() / vals.len() as f32
                    };
                    let stats = [
                        (
                            velt_core::i18n::strings().ui_performance.stat_current_util,
                            fmt_pct1(util as f64),
                        ),
                        (
                            velt_core::i18n::strings().ui_performance.stat_peak_60s,
                            fmt_pct1(peak as f64),
                        ),
                        (
                            velt_core::i18n::strings().ui_performance.stat_avg_60s,
                            fmt_pct1(avg as f64),
                        ),
                        (
                            velt_core::i18n::strings().ui_performance.stat_device_count,
                            fmt_count(
                                npu_count,
                                velt_core::i18n::strings()
                                    .ui_performance
                                    .devices_count_suffix,
                            ),
                        ),
                    ];
                    (title, big, vals, 100.0, stats)
                }
                PerfMetric::History => unreachable!(),
            };

            self.perf_text = Some((title, big_val, max_val, stats));
            self.perf_text_key = Some(text_key);
        }
        let Some((title, big_val, max_val, stats)) = self.perf_text.take() else {
            self.perf_cards = Some((cards, card_count));
            return;
        };
        let mut series_buf = [0.0; 60];
        let series = match self.active_metric {
            PerfMetric::Cpu => state.cpu_history.copy_values(&mut series_buf),
            PerfMetric::Memory => state.mem_history.copy_values(&mut series_buf),
            PerfMetric::Disk => state.active_disk_history().copy_values(&mut series_buf),
            PerfMetric::Network => state
                .active_net_history()
                .map_or(&[][..], |h| h.rx.copy_values(&mut series_buf)),
            PerfMetric::Npu => state.active_npu_history().copy_values(&mut series_buf),
            _ => state.active_gpu_history().copy_values(&mut series_buf),
        };
        let _ = cpu_controls_wrap;
        self.update_horizon_target(series, max_val);

        // Compact single-chart mode (double-click on chart)
        if self.perf_compact {
            self.perf_cards = Some((cards, card_count));
            self.painter
                .fill_vertical_gradient(Rect::new(r.x, r.y, r.w, 68.0), &t.sky_top, &t.sky);
            self.draw_perf_heading(
                Rect::new(px, r.y, pw, 64.0),
                &title,
                velt_core::i18n::strings().ui_performance.last_60s,
                &big_val,
                144.0,
            );
            let chart_y = r.y + 78.0;
            let chart_h = (r.y + r.h - chart_y - 20.0).max(0.0);
            let chart_r = Rect::new(px, chart_y, pw, chart_h);
            self.perf_chart_rect = chart_r;
            self.dbl_regions.push(DoubleClickRegion {
                rect: chart_r,
                action: DoubleClickAction::TogglePerfCompact,
            });
            if self.active_metric == PerfMetric::Cpu && self.cpu_grid_mode {
                self.draw_cpu_graphs(chart_r, state);
            } else {
                let plot_r = Rect::new(r.x, chart_r.y, r.w, chart_r.h.max(40.0));
                self.painter.fill_rect(plot_r, &t.sky);
                self.painter.draw_horizon_curve(
                    61,
                    self.horizon_morph_rev
                        ^ state.view_rev
                        ^ (self.active_metric as u64).wrapping_mul(31),
                    plot_r,
                    &self.horizon_curr,
                    1.0,
                    t.surface,
                    t.ink,
                    fade_color(t.ink, 0.14),
                );
                let is_rate_mbs =
                    matches!(self.active_metric, PerfMetric::Disk | PerfMetric::Network);
                self.draw_horizon_annotations(plot_r, series, is_rate_mbs);
            }
            self.perf_text = Some((title, big_val, max_val, stats));
            return;
        }

        // Logical-processor sparkline grid mode (CPU grid toggle)
        if self.active_metric == PerfMetric::Cpu && self.cpu_grid_mode {
            let strip_r = Rect::new(r.x, r.y + 4.0, r.w, 56.0);
            self.draw_perf_resource_tabs(strip_r, &cards[..card_count], state);
            self.perf_cards = Some((cards, card_count));
            let ctrl_y = strip_r.y + strip_r.h + 8.0;
            let s = state.latest.as_ref().map(|x| &x.summary);
            let logical = s.map_or(0, |x| (x.logical_cpus as usize).max(x.per_core_cpu.len()));
            let p = &velt_core::i18n::strings().ui_performance;
            let is_en = velt_core::i18n::is_en();
            let seg1_w = 82.0;
            let seg2_w = if is_en { 132.0 } else { 112.0 };
            let track_r = Rect::new(px, ctrl_y, seg1_w + seg2_w + 8.0, 28.0);
            let mut seg_buf = std::mem::take(&mut self.fmt_buf);
            let seg2_lbl = format_text(
                &mut seg_buf,
                format_args!("{}{logical})", p.seg_logical_cpu_prefix),
            );
            self.draw_segmented_two(
                track_r,
                seg1_w,
                p.seg_overall_util,
                seg2_lbl,
                false,
                self.cpu_seg_x,
                UiAction::SetCpuGrid(false),
                UiAction::SetCpuGrid(true),
            );
            self.fmt_buf = seg_buf;
            let grid_y = ctrl_y + 36.0;
            let grid_r = Rect::new(px, grid_y, pw, (r.y + r.h - grid_y - 16.0).max(160.0));
            self.perf_chart_rect = grid_r;
            self.dbl_regions.push(DoubleClickRegion {
                rect: grid_r,
                action: DoubleClickAction::TogglePerfCompact,
            });
            self.draw_cpu_graphs(grid_r, state);
            self.perf_text = Some((title, big_val, max_val, stats));
            return;
        }

        // ── 1. Top Sky + Editorial Headline + Full-Bleed Horizon (Shell.tsx + Headline.tsx + Performance.tsx) ──
        let sky_h = (r.h - 430.0).clamp(160.0, (r.h * 0.46).clamp(176.0, 470.0));
        let sky_r = Rect::new(r.x, r.y, r.w, sky_h);
        self.painter
            .fill_vertical_gradient(sky_r, &t.sky_top, &t.sky);

        // Editorial Headline matching `Headline.tsx` (`PerformanceLine`)
        let is_en = velt_core::i18n::is_en();
        let s = state.latest.as_ref().map(|x| &x.summary);
        self.fmt_buf.clear();
        match self.active_metric {
            PerfMetric::Cpu => {
                let cpu_name = s
                    .map(|x| x.cpu_name.as_str())
                    .filter(|n| !n.is_empty())
                    .unwrap_or("CPU");
                let mhz = s.map_or(0, |x| x.cpu_mhz);
                if mhz > 0 {
                    let ghz = mhz as f64 / 1000.0;
                    if is_en {
                        let _ = write!(
                            self.fmt_buf,
                            "{cpu_name} running at {:.2} GHz",
                            Fixed::new(ghz)
                        );
                    } else {
                        let _ = write!(
                            self.fmt_buf,
                            "{cpu_name} 正以 {:.2} GHz 运行",
                            Fixed::new(ghz)
                        );
                    }
                } else {
                    self.fmt_buf.push_str(cpu_name);
                }
            }
            PerfMetric::Memory => {
                let total_b = s.map_or(0, |x| x.memory_total_bytes);
                let pct = state.mem_history.latest();
                self.label_buf.clear();
                write_mem_unit(&mut self.label_buf, total_b, self.byte_unit);
                if is_en {
                    let _ = write!(
                        self.fmt_buf,
                        "{:.0}% of {} memory in use",
                        Fixed::new(pct),
                        self.label_buf
                    );
                } else {
                    let _ = write!(
                        self.fmt_buf,
                        "{} 内存已用 {:.0}%",
                        self.label_buf,
                        Fixed::new(pct)
                    );
                }
            }
            PerfMetric::Gpu => {
                let gpu_name = s
                    .and_then(|x| state.active_gpu(x).map(|g| g.name.as_str()))
                    .or_else(|| s.map(|x| x.gpu_name.as_str()).filter(|n| !n.is_empty()))
                    .unwrap_or("GPU");
                let util = s
                    .and_then(|x| state.active_gpu(x).map(|g| g.utilization_percent))
                    .or_else(|| s.map(|x| x.gpu_utilization_percent))
                    .unwrap_or(0.0);
                if is_en {
                    let _ = write!(self.fmt_buf, "{gpu_name} at {:.0}% load", Fixed::new(util));
                } else {
                    let _ = write!(self.fmt_buf, "{gpu_name} 负载 {:.0}%", Fixed::new(util));
                }
            }
            PerfMetric::Disk => {
                if is_en {
                    let _ = write!(self.fmt_buf, "Disk I/O at {big_val}");
                } else {
                    let _ = write!(self.fmt_buf, "磁盘正以 {big_val} 读写");
                }
            }
            PerfMetric::Network => {
                let adapter_name = state
                    .active_net_adapter()
                    .map(|a| a.name.as_str())
                    .unwrap_or(if is_en { "Network" } else { "网络" });
                if is_en {
                    let _ = write!(self.fmt_buf, "{adapter_name} at {big_val}");
                } else {
                    let _ = write!(self.fmt_buf, "{adapter_name} 正以 {big_val} 收发");
                }
            }
            PerfMetric::Npu | PerfMetric::History => {
                self.fmt_buf.push_str(&title);
            }
        }
        // Top-right RangeSwitch segmented pill (`[ 60 s | 24 h ]`, vertically centered with Headline)
        if self.active_metric == PerfMetric::Gpu {
            let gpu_hint = if is_en {
                "GPU keeps 60 seconds of data"
            } else {
                "显卡只有近 60 秒的数据"
            };
            let hint_w = self.painter.measure_text_width(gpu_hint, FontStyle::Small) + 8.0;
            let headline_w = (pw - hint_w - 14.0).max(100.0);
            self.painter.draw_text(
                &self.fmt_buf,
                Rect::new(px, r.y + 14.0, headline_w, 32.0),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                gpu_hint,
                Rect::new(px + pw - hint_w, r.y + 15.0, hint_w, 30.0),
                FontStyle::Small,
                TextAlign::Right,
                &t.text_2,
            );
        } else {
            let seg_60s = if is_en { "60 s" } else { "60 秒" };
            let seg_24h = if is_en { "24 h" } else { "24 小时" };
            let range_w = 124.0_f32.min((pw * 0.34).max(96.0));
            let range_r = Rect::new(px + pw - range_w, r.y + 14.0, range_w, 32.0);
            let headline_w = (range_r.x - px - 12.0).max(100.0);
            self.painter.draw_text(
                &self.fmt_buf,
                Rect::new(px, r.y + 14.0, headline_w, 32.0),
                FontStyle::Headline,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.fill_rounded_rect(
                range_r,
                8.0,
                &fade_color(
                    t.ink,
                    if t.mode == ThemeMode::Dark {
                        0.08
                    } else {
                        0.055
                    },
                ),
            );
            let seg1_w = (range_w * 0.48).round();
            let left_hit = Rect::new(range_r.x, range_r.y, seg1_w, range_r.h);
            let right_hit = Rect::new(range_r.x + seg1_w, range_r.y, range_r.w - seg1_w, range_r.h);
            let active_pill = Rect::new(
                range_r.x + 3.0,
                range_r.y + 3.0,
                seg1_w - 4.0,
                range_r.h - 6.0,
            );
            self.painter
                .draw_shadow_rounded_rect(active_pill, 6.0, 0.14);
            self.painter.fill_rounded_rect(active_pill, 6.0, &t.raised);
            let right_hov = !self.any_overlay_open()
                && !self.col_menu_open
                && right_hit.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.draw_text(
                seg_60s,
                left_hit,
                FontStyle::Small,
                TextAlign::Center,
                &t.text_1,
            );
            self.painter.draw_text(
                seg_24h,
                right_hit,
                FontStyle::Small,
                TextAlign::Center,
                &if right_hov { t.text_1 } else { t.text_2 },
            );
            self.push_hit(left_hit, UiAction::SelectMetric(self.active_metric));
            self.push_hit(right_hit, UiAction::SelectMetric(PerfMetric::History));
        }

        // Full-bleed Horizon 60s curve carving Sky into Sheet (Horizon.tsx: stroke=ink, peak dot=--peak)
        let plot_r = Rect::new(r.x, r.y + 52.0, r.w, (sky_h - 52.0).max(90.0));
        self.perf_chart_rect = Rect::new(px, plot_r.y, pw, plot_r.h);
        self.dbl_regions.push(DoubleClickRegion {
            rect: plot_r,
            action: DoubleClickAction::TogglePerfCompact,
        });
        self.painter.draw_horizon_curve(
            61,
            self.horizon_morph_rev ^ state.view_rev ^ (self.active_metric as u64).wrapping_mul(31),
            plot_r,
            &self.horizon_curr,
            1.0,
            t.surface,
            t.ink,
            fade_color(t.ink, 0.14),
        );
        let dashed_col = fade_color(t.ink, 0.34);
        let dashed_r = crate::painter::horizon_plot(plot_r);
        if plot_r.h >= 140.0 {
            let rate = matches!(self.active_metric, PerfMetric::Disk | PerfMetric::Network);
            for fraction in [0.25, 0.50, 0.75] {
                let gy = (dashed_r.y + dashed_r.h * (1.0 - fraction)).round() + 0.5;
                self.painter.draw_line(
                    plot_r.x,
                    gy,
                    plot_r.x + plot_r.w,
                    gy,
                    1.0,
                    &fade_color(t.ink, 0.09),
                );
                let value = max_val * fraction;
                let label = if rate {
                    format_rate_mbs_into(&mut self.fmt_buf, value as f64, self.byte_unit, 2)
                } else {
                    format_text(
                        &mut self.fmt_buf,
                        format_args!("{:.0}%", Fixed::new(value as f64)),
                    )
                };
                self.painter.draw_text(
                    label,
                    Rect::new(px, gy - 19.0, 136.0, 18.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
            }
            for ago in [50, 40, 30, 20, 10] {
                let x = dashed_r.x + dashed_r.w * (59 - ago) as f32 / 59.0;
                let label = format_text(&mut self.fmt_buf, format_args!("−{ago}s"));
                self.painter.draw_text(
                    label,
                    Rect::new(x - 24.0, plot_r.y + plot_r.h - 22.0, 48.0, 16.0),
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_3,
                );
            }
        }
        if self.active_metric == PerfMetric::Cpu {
            let mut kbuf = [0.0; 60];
            let kseries = state.kernel_cpu_history.copy_values(&mut kbuf);
            self.painter.draw_dashed_line_chart(
                1,
                state
                    .view_rev
                    .wrapping_mul(8)
                    .wrapping_add(PerfMetric::Cpu as u64),
                recent_plot(dashed_r, kseries.len()),
                kseries,
                100.0,
                dashed_col,
            );
        } else if self.active_metric == PerfMetric::Network {
            let mut tx_buf = [0.0; 60];
            let tx = state
                .active_net_history()
                .map_or(&[][..], |h| h.tx.copy_values(&mut tx_buf));
            self.painter.draw_dashed_line_chart(
                1,
                state
                    .view_rev
                    .wrapping_mul(8)
                    .wrapping_add(PerfMetric::Network as u64),
                recent_plot(dashed_r, tx.len()),
                tx,
                max_val,
                dashed_col,
            );
        }
        self.draw_horizon_annotations(
            plot_r,
            series,
            matches!(self.active_metric, PerfMetric::Disk | PerfMetric::Network),
        );

        // ── 2. Horizontal Resource Tab Strip BELOW Horizon (Performance.tsx `role="tablist"`) ──
        let strip_y = r.y + sky_h + 10.0;
        let strip_h = 56.0;
        let strip_r = Rect::new(r.x, strip_y, r.w, strip_h);
        self.draw_perf_resource_tabs(strip_r, &cards[..card_count], state);
        self.perf_cards = Some((cards, card_count));

        // ── 3. Subtle Resource Controls & Dashed-Line Legend Row ──
        let ctrl_y = strip_y + strip_h + 10.0;
        let p = &velt_core::i18n::strings().ui_performance;
        let mut body_y = ctrl_y + 34.0;
        match self.active_metric {
            PerfMetric::Cpu => {
                // Left-aligned dashed-line legend matching Performance.tsx (border-ink/45)
                let dash_y = (ctrl_y + 13.0).round() + 0.5;
                let dash_c = fade_color(t.ink, 0.45);
                self.painter
                    .draw_line(px, dash_y, px + 5.0, dash_y, 1.5, &dash_c);
                self.painter
                    .draw_line(px + 8.0, dash_y, px + 13.0, dash_y, 1.5, &dash_c);
                self.painter
                    .draw_line(px + 16.0, dash_y, px + 21.0, dash_y, 1.5, &dash_c);
                let hint = if is_en {
                    "Dashed line: kernel time"
                } else {
                    "虚线为内核态占比"
                };
                self.painter.draw_text(
                    hint,
                    Rect::new(px + 27.0, ctrl_y + 4.0, 220.0, 18.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
                // Right-aligned subtle overall / logical-grid toggle
                let logical = s.map_or(0, |x| (x.logical_cpus as usize).max(x.per_core_cpu.len()));
                let seg1_w = 78.0;
                let seg2_w = if is_en { 126.0 } else { 108.0 };
                let track_w = seg1_w + seg2_w + 8.0;
                let track_r = Rect::new((px + pw - track_w).max(px), ctrl_y, track_w, 26.0);
                let mut seg_buf = std::mem::take(&mut self.fmt_buf);
                let seg2_lbl = format_text(
                    &mut seg_buf,
                    format_args!("{}{logical})", p.seg_logical_cpu_prefix),
                );
                self.draw_segmented_two(
                    track_r,
                    seg1_w,
                    p.seg_overall_util,
                    seg2_lbl,
                    true,
                    self.cpu_seg_x,
                    UiAction::SetCpuGrid(false),
                    UiAction::SetCpuGrid(true),
                );
                self.fmt_buf = seg_buf;
            }
            PerfMetric::Disk => {
                let seg_w = if is_en { 90.0 } else { 76.0 };
                let track_w = seg_w * 2.0 + 4.0;
                let track_r = Rect::new((px + pw - track_w).round(), ctrl_y, track_w, 26.0);
                let mut pill_x = px;
                let pill_limit = track_r.x - 10.0;
                self.draw_selector_pill(
                    Rect::new(pill_x, ctrl_y, 74.0, 26.0),
                    p.all_disks,
                    state.selected_disk_instance.is_none(),
                    UiAction::SelectDisk(None),
                );
                pill_x += 80.0;
                if let Some(snap) = state.latest.as_ref() {
                    let mut pbuf = std::mem::take(&mut self.fmt_buf);
                    let mut lbuf = std::mem::take(&mut self.label_buf);
                    let total = snap.summary.disks.len();
                    let active_idx = state
                        .selected_disk_instance
                        .as_deref()
                        .and_then(|sel| snap.summary.disks.iter().position(|d| d.instance == sel));
                    let mut drawn = 0usize;
                    let mut first_hidden: Option<usize> = None;
                    let mut active_drawn = active_idx.is_none();
                    for (idx, disk) in snap.summary.disks.iter().enumerate() {
                        let active = active_idx == Some(idx);
                        let dev_num = disk.device_number.unwrap_or(idx as u32);
                        let lbl = if disk.drive_letters != 0 {
                            velt_core::format_drive_letters(disk.drive_letters, &mut lbuf);
                            format_text(&mut pbuf, format_args!("{dev_num} {lbuf}"))
                        } else {
                            format_text(&mut pbuf, format_args!("{}", disk.instance))
                        };
                        let reserve_overflow = if idx + 1 < total {
                            let rem = total - (idx + 1);
                            let compact = format_text(&mut lbuf, format_args!("+{rem}"));
                            (self.painter.measure_text_width(compact, FontStyle::Small) + 14.0)
                                .clamp(28.0, 56.0)
                                + 6.0
                        } else {
                            0.0
                        };
                        if self.draw_selector_pill_auto(
                            &mut pill_x,
                            ctrl_y,
                            pill_limit - reserve_overflow,
                            lbl,
                            56.0,
                            150.0,
                            active,
                            UiAction::SelectDisk(Some(idx)),
                        ) {
                            drawn += 1;
                            if active {
                                active_drawn = true;
                            }
                        } else {
                            first_hidden = Some(idx);
                            break;
                        }
                    }
                    let remaining = total.saturating_sub(drawn);
                    if remaining > 0 {
                        let cycle_idx =
                            cycle_overflow_disk_index(active_idx, first_hidden.unwrap_or(0), total);
                        let compact = format_text(&mut pbuf, format_args!("+{remaining}"));
                        let cw = (self.painter.measure_text_width(compact, FontStyle::Small)
                            + 14.0)
                            .clamp(28.0, 56.0)
                            .min((pill_limit - px).max(28.0));
                        let cx = pill_x.min(pill_limit - cw).max(px);
                        self.draw_selector_pill(
                            Rect::new(cx, ctrl_y, cw, 26.0),
                            compact,
                            !active_drawn,
                            UiAction::SelectDisk(Some(cycle_idx)),
                        );
                    }
                    self.fmt_buf = pbuf;
                    self.label_buf = lbuf;
                }
                widgets::draw_card_frame(&self.painter, track_r, 8.0, t.subtle, t.border);
                for (idx, (label, is_smart)) in [(p.seg_live_io, false), (p.seg_smart_health, true)]
                    .iter()
                    .enumerate()
                {
                    let sr = Rect::new(
                        track_r.x + 2.0 + idx as f32 * seg_w,
                        track_r.y + 2.0,
                        seg_w,
                        track_r.h - 4.0,
                    );
                    let active = self.disk_smart_view == *is_smart;
                    if active {
                        widgets::draw_card_frame(&self.painter, sr, 6.0, t.panel, t.border);
                    }
                    self.painter.draw_text(
                        label,
                        sr,
                        FontStyle::Small,
                        TextAlign::Center,
                        &if active { t.text_1 } else { t.text_3 },
                    );
                    self.push_hit(sr, UiAction::SetDiskViewSmart(*is_smart));
                }
                if self.disk_smart_view {
                    let btn_w = 88.0;
                    let btn_r = Rect::new(track_r.x - btn_w - 8.0, ctrl_y, btn_w, 26.0);
                    if btn_r.x >= pill_x {
                        self.draw_outline_btn(
                            btn_r,
                            if self.disk_smart_loading {
                                p.btn_reading
                            } else {
                                p.btn_refresh_smart
                            },
                            false,
                            self.disk_smart_loading,
                            UiAction::RefreshDiskSmart,
                        );
                    }
                    let panel_r = Rect::new(px, body_y, pw, (r.y + r.h - body_y - 16.0).max(160.0));
                    self.draw_disk_smart_panel(panel_r, state);
                    self.perf_text = Some((title, big_val, max_val, stats));
                    return;
                }
            }
            PerfMetric::Network => {
                let dns_w = if is_en { 88.0 } else { 80.0 };
                let dns_r = Rect::new((px + pw - dns_w).round(), ctrl_y, dns_w, 26.0);
                self.draw_outline_btn(
                    dns_r,
                    velt_core::i18n::strings().ui_hunter.btn_flush_dns,
                    false,
                    false,
                    UiAction::FlushDnsCache,
                );
                let mut pill_x = px;
                let pill_limit = dns_r.x - 10.0;
                self.list_scroll.viewport = Rect::new(px, ctrl_y, (pill_limit - px).max(0.0), 28.0);
                let all_w = if is_en { 96.0 } else { 76.0 };
                self.draw_selector_pill(
                    Rect::new(pill_x, ctrl_y, all_w, 28.0),
                    p.all_adapters,
                    state.selected_net_adapter.is_none(),
                    UiAction::SelectNetAdapter(None),
                );
                pill_x += all_w + 6.0;
                if let Some(x) = s {
                    let total = x.net_adapters.len();
                    let active_idx = state
                        .selected_net_adapter
                        .and_then(|sel| x.net_adapters.iter().position(|a| a.luid == sel));
                    let mut pbuf = std::mem::take(&mut self.fmt_buf);
                    let mut drawn = 0usize;
                    let mut first_hidden: Option<usize> = None;
                    let mut active_drawn = active_idx.is_none();
                    for (idx, a) in x.net_adapters.iter().enumerate() {
                        let active = active_idx == Some(idx);
                        let reserve_overflow = if idx + 1 < total {
                            let rem = total - (idx + 1);
                            let compact = format_text(&mut pbuf, format_args!("+{rem}"));
                            (self.painter.measure_text_width(compact, FontStyle::Small) + 14.0)
                                .clamp(28.0, 56.0)
                                + 6.0
                        } else {
                            0.0
                        };
                        if self.draw_selector_pill_auto(
                            &mut pill_x,
                            ctrl_y,
                            pill_limit - reserve_overflow,
                            &a.name,
                            76.0,
                            180.0,
                            active,
                            UiAction::SelectNetAdapter(Some(a.luid)),
                        ) {
                            drawn += 1;
                            if active {
                                active_drawn = true;
                            }
                        } else {
                            first_hidden = Some(idx);
                            break;
                        }
                    }
                    let remaining = total.saturating_sub(drawn);
                    if remaining > 0 {
                        let cycle_idx =
                            cycle_overflow_disk_index(active_idx, first_hidden.unwrap_or(0), total);
                        let cycle_luid = x.net_adapters.get(cycle_idx).map(|a| a.luid);
                        let compact = format_text(&mut pbuf, format_args!("+{remaining}"));
                        let cw = (self.painter.measure_text_width(compact, FontStyle::Small)
                            + 14.0)
                            .clamp(28.0, 56.0)
                            .min((pill_limit - px).max(28.0));
                        let cx = pill_x.min(pill_limit - cw).max(px);
                        self.draw_selector_pill(
                            Rect::new(cx, ctrl_y, cw, 26.0),
                            compact,
                            !active_drawn,
                            UiAction::SelectNetAdapter(cycle_luid),
                        );
                    }
                    self.fmt_buf = pbuf;
                }
            }
            PerfMetric::Gpu => {
                if let Some(snap) = state.latest.as_ref()
                    && snap.summary.gpus.len() > 1
                {
                    let active_luid = state
                        .selected_gpu_luid
                        .or_else(|| snap.summary.gpus.first().map(|g| g.luid));
                    let mut pill_x = px;
                    let pill_limit = px + pw;
                    let mut pbuf = std::mem::take(&mut self.fmt_buf);
                    let active_idx = active_luid
                        .and_then(|sel| snap.summary.gpus.iter().position(|g| g.luid == sel));
                    for (idx, gpu) in snap.summary.gpus.iter().enumerate() {
                        let active = active_idx == Some(idx);
                        let lbl = format_text(&mut pbuf, format_args!("GPU {idx} · {}", gpu.name));
                        if !self.draw_selector_pill_auto(
                            &mut pill_x,
                            ctrl_y,
                            pill_limit,
                            lbl,
                            92.0,
                            220.0,
                            active,
                            UiAction::SelectGpu(Some(gpu.luid)),
                        ) {
                            break;
                        }
                    }
                    self.fmt_buf = pbuf;
                } else {
                    body_y = ctrl_y + 6.0;
                }
            }
            PerfMetric::Memory | PerfMetric::Npu | PerfMetric::History => {
                body_y = ctrl_y + 6.0;
            }
        }

        // ── 4. 2-Column Main Body: Left Detail + Right `Top users` (`Users5`) ──
        let body_y = body_y + (1.0 - self.perf_body_anim.clamp(0.0, 1.0)) * 8.0;
        let body_h = (r.y + r.h - body_y - 14.0).max(140.0);
        let show_users = pw >= 740.0;
        let users_w = if show_users { 270.0 } else { 0.0 };
        let col_gap = if show_users { 32.0 } else { 0.0 };
        let left_w = (pw - users_w - col_gap).max(220.0);
        let left_r = Rect::new(px, body_y, left_w, body_h);

        if show_users {
            let users_r = Rect::new(left_r.x + left_r.w + col_gap, body_y, users_w, body_h);
            self.draw_perf_top_users(users_r, state);
        }

        if self.active_metric == PerfMetric::Gpu {
            self.draw_gpu_performance_view(left_r, left_r.x, left_r.y, left_r.w, state);
            self.perf_text = Some((title, big_val, max_val, stats));
            return;
        }

        let mut memory_tooltip = None;
        let stats_y = if self.active_metric == PerfMetric::Cpu {
            let cores_h = self
                .draw_perf_cpu_cores_bars(Rect::new(left_r.x, left_r.y, left_r.w, 134.0), state);
            left_r.y + cores_h + 18.0
        } else if self.active_metric == PerfMetric::Memory {
            // Borderless Memory Composition bar + legend matching `Performance.tsx` (`MemView`)
            let comp_r = Rect::new(left_r.x, left_r.y, left_r.w, 82.0);
            self.mem_comp_rect = comp_r;
            let (total_b, used_b, cache_b) = if self.memory_overview.phys_total_bytes > 0 {
                (
                    self.memory_overview.phys_total_bytes,
                    self.memory_overview.phys_used_bytes,
                    self.memory_overview.system_cache_bytes,
                )
            } else if let Some(s) = state.latest.as_ref() {
                (s.summary.memory_total_bytes, s.summary.memory_used_bytes, 0)
            } else {
                (0, 0, 0)
            };
            let telemetry_pending = state
                .latest
                .as_ref()
                .is_none_or(|s| s.summary.telemetry_pending);
            let compressed_b = state
                .latest
                .as_ref()
                .filter(|s| !s.summary.telemetry_pending)
                .and_then(|s| s.summary.memory_compressed_bytes);
            let compression_status = state
                .latest
                .as_ref()
                .filter(|s| !s.summary.telemetry_pending)
                .map_or(velt_core::MemoryCompressionStatus::Unavailable, |s| {
                    s.summary.memory_compression_status
                });
            let comp =
                compute_memory_composition(total_b, used_b, compressed_b.unwrap_or(0), cache_b);
            self.painter.draw_text(
                p.mem_comp_title,
                Rect::new(comp_r.x, comp_r.y, 200.0, 20.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            self.fmt_buf.clear();
            self.fmt_buf.push_str(p.mem_comp_in_use);
            write_mem_unit(&mut self.fmt_buf, used_b, self.byte_unit);
            self.fmt_buf.push_str(p.mem_comp_avail);
            write_mem_unit(&mut self.fmt_buf, comp.avail_bytes, self.byte_unit);
            self.painter.draw_text(
                &self.fmt_buf,
                Rect::new(
                    comp_r.x + 200.0,
                    comp_r.y + 2.0,
                    (comp_r.w - 200.0).max(40.0),
                    18.0,
                ),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_3,
            );

            let bar_r = Rect::new(comp_r.x, comp_r.y + 28.0, comp_r.w.max(12.0), 16.0);
            self.painter.fill_rounded_rect(bar_r, 6.0, &t.track);
            let active_col = t.ink;
            let comp_col = fade_color(t.ink, 0.50);
            let cache_col = fade_color(t.ink, 0.22);
            let mut seg_rects = [Rect::default(); 3];
            let mut hovered_seg: Option<usize> = None;
            if total_b > 0 {
                self.mem_comp_targets = [
                    comp.active_used_ratio,
                    comp.compressed_ratio,
                    comp.cache_ratio,
                ];
                if !self.mem_comp_initialized {
                    self.anim_mem_comp = self.mem_comp_targets;
                    self.mem_comp_initialized = true;
                }
                let anim_active = self.anim_mem_comp[0].clamp(0.0, 1.0);
                let anim_comp = self.anim_mem_comp[1].clamp(0.0, 1.0 - anim_active);
                let anim_cache =
                    self.anim_mem_comp[2].clamp(0.0, (1.0 - anim_active - anim_comp).max(0.0));
                seg_rects = memory_bar_segments(bar_r, [anim_active, anim_comp, anim_cache]);
                if !self.any_overlay_open() {
                    for (idx, sr) in seg_rects.iter().enumerate() {
                        if sr.w > 0.0 && sr.contains(self.hover_pos.0, self.hover_pos.1) {
                            hovered_seg = Some(idx);
                            break;
                        }
                    }
                }
            }
            let free_b = comp.avail_bytes.saturating_sub(comp.cache_bytes);
            let legend_items = [
                (
                    p.mem_seg_active,
                    Some(comp.active_used_bytes),
                    false,
                    active_col,
                ),
                (
                    p.mem_seg_compressed,
                    compressed_b.map(|_| comp.compressed_bytes),
                    true,
                    comp_col,
                ),
                (p.mem_seg_standby, Some(comp.cache_bytes), false, cache_col),
                (p.mem_seg_free, Some(free_b), false, t.border_strong),
            ];
            let ly = comp_r.y + 54.0;
            // Detect legend hover for interactive segment dimming (Performance.tsx MemView)
            if hovered_seg.is_none() && !self.any_overlay_open() {
                let mut lx_chk = comp_r.x;
                for (idx, (lbl, bytes, is_compressed, _)) in legend_items.iter().enumerate() {
                    self.fmt_buf.clear();
                    let _ = write!(self.fmt_buf, "{lbl} (");
                    if *is_compressed {
                        write_compressed_memory_value(
                            &mut self.fmt_buf,
                            telemetry_pending,
                            *bytes,
                            compression_status,
                            self.byte_unit,
                        );
                    } else if let Some(b) = bytes {
                        write_mem_unit(&mut self.fmt_buf, *b, self.byte_unit);
                    }
                    self.fmt_buf.push(')');
                    let tw = self
                        .painter
                        .measure_text_width(&self.fmt_buf, FontStyle::Small);
                    if lx_chk + 12.0 + tw > comp_r.x + comp_r.w {
                        break;
                    }
                    let lr = Rect::new(lx_chk, ly, 11.0 + tw + 4.0, 18.0);
                    if lr.contains(self.hover_pos.0, self.hover_pos.1) {
                        hovered_seg = Some(idx);
                        break;
                    }
                    lx_chk += 11.0 + tw + 16.0;
                }
            }
            if total_b > 0 {
                let seg_cols = [active_col, comp_col, cache_col];
                let seg_rads = [5.0_f32, 3.0, 3.0];
                for idx in 0..3 {
                    let sr = seg_rects[idx];
                    if sr.w > 0.0 {
                        let col = if let Some(h) = hovered_seg {
                            if h == idx {
                                seg_cols[idx]
                            } else {
                                fade_color(seg_cols[idx], 0.30)
                            }
                        } else {
                            seg_cols[idx]
                        };
                        self.painter.fill_rounded_rect(sr, seg_rads[idx], &col);
                    }
                }
            }
            let mut lx = comp_r.x;
            for (idx, (lbl, bytes, is_compressed, col)) in legend_items.into_iter().enumerate() {
                self.fmt_buf.clear();
                let _ = write!(self.fmt_buf, "{lbl} (");
                if is_compressed {
                    write_compressed_memory_value(
                        &mut self.fmt_buf,
                        telemetry_pending,
                        bytes,
                        compression_status,
                        self.byte_unit,
                    );
                } else if let Some(b) = bytes {
                    write_mem_unit(&mut self.fmt_buf, b, self.byte_unit);
                }
                self.fmt_buf.push(')');
                let tw = self
                    .painter
                    .measure_text_width(&self.fmt_buf, FontStyle::Small);
                if lx + 12.0 + tw > comp_r.x + comp_r.w {
                    break;
                }
                let dimmed = hovered_seg.is_some_and(|h| h != idx);
                let dot_c = if dimmed { fade_color(col, 0.35) } else { col };
                let txt_c = if dimmed {
                    fade_color(t.text_2, 0.45)
                } else if hovered_seg == Some(idx) {
                    t.text_1
                } else {
                    t.text_2
                };
                self.painter.fill_circle(lx + 4.0, ly + 8.0, 3.5, &dot_c);
                self.painter.draw_text(
                    &self.fmt_buf,
                    Rect::new(lx + 11.0, ly, tw + 4.0, 16.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &txt_c,
                );
                lx += 11.0 + tw + 16.0;
            }
            if total_b > 0
                && !self.any_overlay_open()
                && comp_r.contains(self.hover_pos.0, self.hover_pos.1)
            {
                memory_tooltip = Some((
                    comp_r,
                    comp,
                    telemetry_pending,
                    compressed_b,
                    compression_status,
                ));
            }
            comp_r.y + comp_r.h + 18.0
        } else if self.active_metric == PerfMetric::Disk {
            let spec_r = Rect::new(left_r.x, left_r.y, left_r.w, 66.0);
            self.draw_disk_spec_strip(spec_r, state);
            spec_r.y + spec_r.h + 14.0
        } else {
            left_r.y
        };

        let stat_h = 56.0;
        let stat_items = [
            (stats[0].0, stats[0].1.as_str()),
            (stats[1].0, stats[1].1.as_str()),
            (stats[2].0, stats[2].1.as_str()),
            (stats[3].0, stats[3].1.as_str()),
        ];
        widgets::draw_stat_tiles(
            &self.painter,
            &t,
            left_r.x,
            stats_y,
            left_r.w,
            stat_h,
            &stat_items,
        );

        if self.active_metric == PerfMetric::Cpu {
            let row2_r = Rect::new(left_r.x, stats_y + stat_h + 10.0, left_r.w, 54.0);
            self.painter.draw_line(
                row2_r.x,
                row2_r.y.round() + 0.5,
                row2_r.x + row2_r.w,
                row2_r.y.round() + 0.5,
                1.0,
                &t.border,
            );
            let col_w = (left_r.w - 16.0) / 3.0;
            let k_pct = state.kernel_cpu_history.latest();
            let tot_time_pct = s
                .and_then(|x| x.cpu_time_rate())
                .unwrap_or_else(|| state.cpu_history.latest());
            let (k_pct, u_pct) = cpu_kernel_user_breakdown(tot_time_pct, k_pct);
            let logical = s.map_or(0, |x| (x.logical_cpus as usize).max(x.per_core_cpu.len()));
            let ku_txt = if s.and_then(|x| x.cpu_rate()).is_some() {
                format_text(
                    &mut self.fmt_buf,
                    format_args!("{:.1}% / {:.1}%", Fixed::new(k_pct), Fixed::new(u_pct)),
                )
            } else {
                p.pending_sample
            };
            let core_txt = format_text(
                &mut self.label_buf,
                format_args!("{logical}{}", p.logical_proc_suffix),
            );
            for (i, (k, v)) in [
                (p.kv_kernel_user, ku_txt),
                (p.kv_topology, core_txt),
                (p.kv_isa, cpu_isa_label()),
            ]
            .into_iter()
            .enumerate()
            {
                let cx = row2_r.x + i as f32 * col_w;
                self.painter.draw_text(
                    k,
                    Rect::new(cx, row2_r.y + 8.0, col_w - 8.0, 16.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
                self.painter.draw_text(
                    v,
                    Rect::new(cx, row2_r.y + 27.0, col_w - 8.0, 20.0),
                    FontStyle::Mono,
                    TextAlign::Left,
                    &t.text_1,
                );
            }
        }

        if self.active_metric == PerfMetric::Network {
            #[cfg(test)]
            {
                self.net_stats_bottom_y = stats_y + stat_h;
                self.net_adapter_panel_y = stats_y + stat_h + 14.0;
            }
        }
        if let Some((comp_r, comp, telemetry_pending, compressed_b, compression_status)) =
            memory_tooltip
        {
            let tip_w = (comp_r.w).min(360.0);
            let tip_h = 84.0;
            let tip_r = Rect::new(
                (comp_r.x + comp_r.w - tip_w).max(r.x + 12.0),
                comp_r.y + comp_r.h + 6.0,
                tip_w,
                tip_h,
            );
            self.painter.draw_shadow_rounded_rect(tip_r, 8.0, 0.9);
            widgets::draw_card_frame(&self.painter, tip_r, 8.0, t.surface, t.border_strong);
            self.fmt_buf.clear();
            self.fmt_buf.push_str(if compressed_b.is_some() {
                p.mem_in_use_uncompressed
            } else {
                p.mem_in_use_colon
            });
            write_mem_unit(&mut self.fmt_buf, comp.active_used_bytes, self.byte_unit);
            self.painter.draw_text(
                &self.fmt_buf,
                Rect::new(tip_r.x + 12.0, tip_r.y + 8.0, tip_r.w - 24.0, 16.0),
                FontStyle::SmallMono,
                TextAlign::Left,
                &t.text_1,
            );
            self.fmt_buf.clear();
            self.fmt_buf.push_str(p.mem_compressed_colon);
            write_compressed_memory_value(
                &mut self.fmt_buf,
                telemetry_pending,
                compressed_b.map(|_| comp.compressed_bytes),
                compression_status,
                self.byte_unit,
            );
            self.fmt_buf.push_str(p.mem_sys_cache_mid);
            write_mem_unit(&mut self.fmt_buf, comp.cache_bytes, self.byte_unit);
            self.fmt_buf.push_str(p.mem_avail_mid);
            write_mem_unit(&mut self.fmt_buf, comp.avail_bytes, self.byte_unit);
            self.painter.draw_text(
                &self.fmt_buf,
                Rect::new(tip_r.x + 12.0, tip_r.y + 28.0, tip_r.w - 24.0, 16.0),
                FontStyle::SmallMono,
                TextAlign::Left,
                &t.text_2,
            );
            self.painter.draw_text(
                p.mem_formula_note,
                Rect::new(tip_r.x + 12.0, tip_r.y + 52.0, tip_r.w - 24.0, 20.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        }
        self.perf_text = Some((title, big_val, max_val, stats));
    }

    fn draw_disk_spec_strip(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        self.painter.draw_line(
            r.x,
            r.y.round() + 0.5,
            r.x + r.w,
            r.y.round() + 0.5,
            1.0,
            &t.border,
        );
        let p = &velt_core::i18n::strings().ui_performance;
        let summary = state.latest.as_ref().map(|s| &s.summary);
        let active_disk = summary.and_then(|s| {
            state
                .active_disk(s)
                .or_else(|| (s.disks.len() == 1).then(|| &s.disks[0]))
        });
        let detail = summary.and_then(|s| {
            let cat = s.disk_catalog.as_deref()?;
            if let Some(d) = active_disk {
                d.device_number.and_then(|n| cat.find_by_device_number(n))
            } else if cat.disks.len() == 1 {
                Some(&cat.disks[0])
            } else {
                None
            }
        });

        let inner_w = (r.w - 28.0).max(0.0);
        let col_w = [
            inner_w * 0.25,
            inner_w * 0.12,
            inner_w * 0.16,
            inner_w * 0.12,
            inner_w * 0.35,
        ];
        let mut buf = std::mem::take(&mut self.fmt_buf);
        let mut lbuf = std::mem::take(&mut self.label_buf);

        // Col 0: Queue Length / Avg. Response
        lbuf.clear();
        let _ = write!(lbuf, "{} / {}", p.stat_queue_len, p.stat_avg_latency);
        buf.clear();
        if let Some(d) = active_disk {
            match d.queue_length {
                Some(q) => {
                    let _ = write!(buf, "{:.1}", Fixed::new(q as f32));
                }
                None => buf.push('—'),
            }
            buf.push_str(" / ");
            match d.avg_latency_ms {
                Some(ms) => {
                    let _ = write!(buf, "{:.2} ms", Fixed::new(ms as f32));
                }
                None => buf.push('—'),
            }
        } else {
            buf.push('—');
        }
        let cx0 = r.x + 14.0;
        self.painter.draw_text(
            &lbuf,
            Rect::new(cx0, r.y + 11.0, (col_w[0] - 10.0).max(20.0), 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            &buf,
            Rect::new(cx0, r.y + 31.0, (col_w[0] - 10.0).max(20.0), 22.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_1,
        );

        // Col 1: Interface
        buf.clear();
        if let Some(d) = detail {
            d.write_interface_label(&mut buf);
        } else {
            buf.push('—');
        }
        let cx1 = cx0 + col_w[0];
        self.painter.draw_text(
            p.disk_spec_interface,
            Rect::new(cx1, r.y + 11.0, (col_w[1] - 10.0).max(20.0), 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            &buf,
            Rect::new(cx1, r.y + 31.0, (col_w[1] - 10.0).max(20.0), 22.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_1,
        );

        // Col 2: Transfer Mode
        buf.clear();
        if let Some(d) = detail {
            d.write_transfer_mode(&mut buf);
        } else {
            buf.push('—');
        }
        let cx2 = cx1 + col_w[1];
        self.painter.draw_text(
            p.disk_spec_transfer,
            Rect::new(cx2, r.y + 11.0, (col_w[2] - 10.0).max(20.0), 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            &buf,
            Rect::new(cx2, r.y + 31.0, (col_w[2] - 10.0).max(20.0), 22.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_1,
        );

        // Col 3: Standard
        buf.clear();
        if let Some(d) = detail {
            d.write_standard(&mut buf);
        } else {
            buf.push('—');
        }
        let cx3 = cx2 + col_w[2];
        self.painter.draw_text(
            p.disk_spec_standard,
            Rect::new(cx3, r.y + 11.0, (col_w[3] - 10.0).max(20.0), 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            &buf,
            Rect::new(cx3, r.y + 31.0, (col_w[3] - 10.0).max(20.0), 22.0),
            FontStyle::SmallMono,
            TextAlign::Left,
            &t.text_1,
        );

        // Col 4: Supported Features
        buf.clear();
        if let Some(d) = detail {
            let f = d.features;
            let mut push_feat = |label: &str| {
                if !buf.is_empty() {
                    buf.push_str(", ");
                }
                buf.push_str(label);
            };
            if f.trim_enabled == Some(true) {
                push_feat(p.feat_trim);
            }
            if f.write_cache_enabled == Some(true) {
                push_feat(p.feat_write_cache);
            }
            if f.volatile_write_cache_present == Some(true) {
                push_feat(p.feat_vwc);
            }
            if f.ata_smart_supported == Some(true) {
                push_feat(p.feat_smart);
            }
            if f.ncq_supported == Some(true) {
                push_feat(p.feat_ncq);
            }
        }
        if buf.is_empty() {
            buf.push('—');
        }
        let cx4 = cx3 + col_w[3];
        self.painter.draw_text(
            p.disk_spec_features,
            Rect::new(cx4, r.y + 11.0, (col_w[4] - 10.0).max(20.0), 16.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        self.painter.draw_text(
            &buf,
            Rect::new(cx4, r.y + 31.0, (col_w[4] - 10.0).max(20.0), 22.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_1,
        );

        self.fmt_buf = buf;
        self.label_buf = lbuf;
    }

    #[inline(never)]
    fn draw_disk_smart_panel(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        let selected_drive = state
            .latest
            .as_ref()
            .and_then(|s| state.active_disk(&s.summary))
            .and_then(|d| velt_core::parse_physical_drive_index(&d.instance));

        let matching_count = self
            .disk_smart_health
            .iter()
            .filter(|h| selected_drive.is_none_or(|idx| h.drive_index == idx))
            .count();

        if self.disk_smart_loading && matching_count == 0 {
            let summary_r = Rect::new(r.x, r.y, r.w, 92.0);
            widgets::draw_card_frame(&self.painter, summary_r, 12.0, t.panel, t.border);
            self.painter.draw_text(
                velt_core::i18n::strings().ui_performance.smart_loading,
                summary_r,
                FontStyle::Body,
                TextAlign::Center,
                &t.text_3,
            );
            return;
        }

        if matching_count == 0 {
            let summary_r = Rect::new(r.x, r.y, r.w, 92.0);
            widgets::draw_card_frame(&self.painter, summary_r, 12.0, t.panel, t.border);
            self.painter.draw_text(
                velt_core::i18n::strings().ui_performance.smart_empty_hint,
                summary_r,
                FontStyle::Small,
                TextAlign::Center,
                &t.text_3,
            );
            return;
        }

        const SUMMARY_H: f32 = 92.0;
        const CARD_H: f32 = 68.0;
        const ROW_GAP: f32 = 10.0;
        const BLOCK_H: f32 = SUMMARY_H + 12.0 + CARD_H * 2.0 + ROW_GAP;
        const BLOCK_GAP: f32 = 16.0;

        let total_h =
            matching_count as f32 * BLOCK_H + matching_count.saturating_sub(1) as f32 * BLOCK_GAP;
        self.list_scroll.viewport = r;
        self.list_scroll.content_h = total_h;
        self.list_scroll.clamp(r.h, total_h);
        let scroll_y = self.list_scroll.offset;
        let show_scrollbar = total_h > r.h + 1.0;
        let content_w = if show_scrollbar {
            (r.w - 10.0).max(160.0)
        } else {
            r.w
        };

        let clip = self.painter.push_clip(r);
        let mut slot = 0usize;
        for health_idx in 0..self.disk_smart_health.len() {
            if let Some(target_drive) = selected_drive
                && self.disk_smart_health[health_idx].drive_index != target_drive
            {
                continue;
            }
            let block_y = r.y - scroll_y + slot as f32 * (BLOCK_H + BLOCK_GAP);
            slot += 1;
            if block_y + BLOCK_H < r.y || block_y > r.y + r.h {
                continue;
            }
            self.draw_single_disk_smart_block(
                Rect::new(r.x, block_y, content_w, BLOCK_H),
                health_idx,
            );
        }
        drop(clip);
        if show_scrollbar {
            self.list_scroll
                .draw_scrollbar(&self.painter, t, self.hover_pos);
        }
    }

    #[inline(never)]
    fn draw_single_disk_smart_block(&mut self, r: Rect, health_idx: usize) {
        let t = self.theme;
        let summary_h = 92.0;
        let summary_r = Rect::new(r.x, r.y, r.w, summary_h);
        widgets::draw_card_frame(&self.painter, summary_r, 12.0, t.panel, t.border);

        let status = self.disk_smart_health[health_idx].status;
        let drive_index = self.disk_smart_health[health_idx].drive_index;
        let protocol = self.disk_smart_health[health_idx].protocol;
        let remaining_life_percent = self.disk_smart_health[health_idx].remaining_life_percent;
        let temperature_celsius = self.disk_smart_health[health_idx].temperature_celsius;
        let power_on_hours = self.disk_smart_health[health_idx].power_on_hours;
        let power_cycles = self.disk_smart_health[health_idx].power_cycles;
        let data_read_bytes = self.disk_smart_health[health_idx].data_read_bytes;
        let data_written_bytes = self.disk_smart_health[health_idx].data_written_bytes;
        let media_errors = self.disk_smart_health[health_idx].media_errors;

        let status_col = match status {
            SmartHealthStatus::Healthy => t.metric_color(MetricKind::Disk),
            SmartHealthStatus::Warning => t.amber,
            SmartHealthStatus::Critical => t.danger,
            SmartHealthStatus::ProtectedSkipped
            | SmartHealthStatus::Sleeping
            | SmartHealthStatus::AccessDenied
            | SmartHealthStatus::Unavailable => t.text_3,
        };

        let model_txt = format_text(
            &mut self.fmt_buf,
            format_args!(
                "{} · PhysicalDrive{} · {}",
                self.disk_smart_health[health_idx].model,
                drive_index,
                protocol.label()
            ),
        );
        self.painter.draw_text(
            model_txt,
            Rect::new(
                summary_r.x + 16.0,
                summary_r.y + 14.0,
                (summary_r.w - 200.0).max(120.0),
                20.0,
            ),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );

        let badge_w = 160.0;
        let badge_r = Rect::new(
            summary_r.x + summary_r.w - badge_w - 16.0,
            summary_r.y + 12.0,
            badge_w,
            24.0,
        );
        self.painter
            .fill_rounded_rect(badge_r, 6.0, &fade_color(status_col, 0.14));
        self.painter.draw_text(
            status.label(),
            badge_r,
            FontStyle::Small,
            TextAlign::Center,
            &status_col,
        );

        if let Some(life) = remaining_life_percent {
            let life_txt = format_text(
                &mut self.fmt_buf,
                format_args!(
                    "{}{life}%",
                    velt_core::i18n::strings().ui_performance.smart_life_prefix
                ),
            );
            self.painter.draw_text(
                life_txt,
                Rect::new(summary_r.x + 16.0, summary_r.y + 42.0, 120.0, 16.0),
                FontStyle::SmallMono,
                TextAlign::Left,
                &t.text_2,
            );
            self.painter.draw_text(
                &self.disk_smart_health[health_idx].status_detail,
                Rect::new(
                    summary_r.x + 140.0,
                    summary_r.y + 42.0,
                    (summary_r.w - 156.0).max(80.0),
                    16.0,
                ),
                FontStyle::Small,
                TextAlign::Right,
                &t.text_3,
            );
            let bar_r = Rect::new(
                summary_r.x + 16.0,
                summary_r.y + 66.0,
                (summary_r.w - 32.0).max(20.0),
                8.0,
            );
            widgets::draw_progress_bar(
                &self.painter,
                &t,
                bar_r,
                f32::from(life),
                status_col,
                2.0,
                -1.0,
            );
        } else {
            self.painter.draw_text(
                &self.disk_smart_health[health_idx].status_detail,
                Rect::new(
                    summary_r.x + 16.0,
                    summary_r.y + 48.0,
                    (summary_r.w - 32.0).max(80.0),
                    20.0,
                ),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        }

        // 3x2 grid of key metric cards.
        let grid_y = summary_r.y + summary_r.h + 12.0;
        let col_gap = 10.0;
        let row_gap = 10.0;
        let card_w = ((r.w - col_gap * 2.0) / 3.0).max(80.0);
        let card_h = 68.0;

        for idx in 0..6 {
            let col = idx % 3;
            let row = idx / 3;
            let cr = Rect::new(
                r.x + col as f32 * (card_w + col_gap),
                grid_y + row as f32 * (card_h + row_gap),
                card_w,
                card_h,
            );
            widgets::draw_card_frame(&self.painter, cr, 9.0, t.panel, t.border);

            let label = match idx {
                0 => velt_core::i18n::strings().ui_performance.smart_stat_health,
                1 => velt_core::i18n::strings().ui_performance.smart_stat_temp,
                2 => velt_core::i18n::strings().ui_performance.smart_stat_life,
                3 => velt_core::i18n::strings().ui_performance.smart_stat_power,
                4 => velt_core::i18n::strings().ui_performance.smart_stat_rw,
                _ => velt_core::i18n::strings().ui_performance.smart_stat_errors,
            };
            self.painter.draw_text(
                label,
                Rect::new(cr.x + 12.0, cr.y + 10.0, cr.w - 24.0, 14.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );

            let val_txt = match idx {
                0 => status.label(),
                1 => {
                    if let Some(temp) = temperature_celsius {
                        format_text(&mut self.fmt_buf, format_args!("{temp} °C"))
                    } else {
                        "—"
                    }
                }
                2 => {
                    if let Some(life) = remaining_life_percent {
                        format_text(&mut self.fmt_buf, format_args!("{life}%"))
                    } else {
                        "—"
                    }
                }
                3 => match (power_on_hours, power_cycles) {
                    (Some(h), Some(c)) => {
                        let p = &velt_core::i18n::strings().ui_performance;
                        format_text(
                            &mut self.fmt_buf,
                            format_args!(
                                "{h}{} · {c}{}",
                                p.smart_hours_suffix, p.smart_count_suffix
                            ),
                        )
                    }
                    (Some(h), None) => format_text(
                        &mut self.fmt_buf,
                        format_args!(
                            "{h}{}",
                            velt_core::i18n::strings().ui_performance.smart_hours_suffix
                        ),
                    ),
                    (None, Some(c)) => format_text(
                        &mut self.fmt_buf,
                        format_args!(
                            "{c}{}",
                            velt_core::i18n::strings().ui_performance.smart_count_suffix
                        ),
                    ),
                    (None, None) => "—",
                },
                4 => {
                    self.fmt_buf.clear();
                    match (data_read_bytes, data_written_bytes) {
                        (Some(rb), Some(wb)) => {
                            write_mem_unit(&mut self.fmt_buf, rb, self.byte_unit);
                            self.fmt_buf.push_str(" / ");
                            write_mem_unit(&mut self.fmt_buf, wb, self.byte_unit);
                        }
                        (Some(rb), None) => {
                            self.fmt_buf.push_str(
                                velt_core::i18n::strings().ui_performance.smart_read_prefix,
                            );
                            write_mem_unit(&mut self.fmt_buf, rb, self.byte_unit);
                        }
                        (None, Some(wb)) => {
                            self.fmt_buf.push_str(
                                velt_core::i18n::strings().ui_performance.smart_write_prefix,
                            );
                            write_mem_unit(&mut self.fmt_buf, wb, self.byte_unit);
                        }
                        (None, None) => self.fmt_buf.push('—'),
                    }
                    &self.fmt_buf
                }
                _ => {
                    if let Some(errs) = media_errors {
                        format_text(
                            &mut self.fmt_buf,
                            format_args!(
                                "{errs}{} · {}",
                                velt_core::i18n::strings()
                                    .ui_performance
                                    .smart_errors_suffix,
                                protocol.label()
                            ),
                        )
                    } else {
                        protocol.label()
                    }
                }
            };
            self.painter.draw_text(
                val_txt,
                Rect::new(cr.x + 12.0, cr.y + 32.0, cr.w - 24.0, 20.0),
                FontStyle::Mono,
                TextAlign::Left,
                &t.text_1,
            );
        }
    }

    #[inline(never)]
    fn draw_gpu_performance_view(
        &mut self,
        right_r: Rect,
        px: f32,
        top_y: f32,
        pw: f32,
        state: &AppState,
    ) {
        let t = self.theme;
        let p = &velt_core::i18n::strings().ui_performance;
        let _clip = self.painter.push_clip(right_r);

        let avail_h = (right_r.y + right_r.h - top_y - 14.0).max(180.0);
        let compact_v = avail_h < 440.0;
        let gap_v = if compact_v { 8.0 } else { 12.0 };
        let gap_h = 12.0;
        let spec_h = if compact_v { 96.0 } else { 118.0 };
        let charts_total_h = (avail_h - spec_h - gap_v * 3.0).max(150.0);
        let eng_row_h = (charts_total_h * 0.34).clamp(54.0, 156.0);
        let mem_row_h = (charts_total_h - eng_row_h * 2.0).clamp(54.0, 152.0);
        let card_w = ((pw - gap_h) * 0.5).max(80.0);

        let engine_grid_r = Rect::new(px, top_y, pw, eng_row_h * 2.0 + gap_v);
        self.perf_chart_rect = engine_grid_r;
        self.dbl_regions.push(DoubleClickRegion {
            rect: engine_grid_r,
            action: DoubleClickAction::TogglePerfCompact,
        });

        let summary = state.latest.as_ref().map(|s| &s.summary);
        let active_gpu = summary.and_then(|s| state.active_gpu(s));
        let detail = state.active_gpu_detail_history();
        let rev_base = state.view_rev.wrapping_mul(16);

        let gpu_col = t.metric_color(MetricKind::Gpu);
        let gpu_fill = fade_color(
            gpu_col,
            if t.mode == ThemeMode::Dark {
                0.16
            } else {
                0.11
            },
        );
        let mem_col = t.metric_color(MetricKind::Memory);
        let mem_fill = fade_color(
            mem_col,
            if t.mode == ThemeMode::Dark {
                0.16
            } else {
                0.11
            },
        );

        let mut series_buf = [0.0f32; 60];
        let engines: [(
            &'static str,
            f32,
            Option<&velt_state::RingBuffer<60>>,
            usize,
        ); 4] = [
            (
                p.gpu_engine_3d,
                active_gpu.map_or(0.0, |g| g.engine_3d),
                detail.map(|h| &h.engine_3d),
                2,
            ),
            (
                p.gpu_engine_copy,
                active_gpu.map_or(0.0, |g| g.engine_copy),
                detail.map(|h| &h.engine_copy),
                3,
            ),
            (
                p.gpu_engine_video_decode,
                active_gpu.map_or(0.0, |g| g.engine_video_decode),
                detail.map(|h| &h.engine_video_decode),
                4,
            ),
            (
                p.gpu_engine_video_encode,
                active_gpu.map_or(0.0, |g| g.engine_video_encode),
                detail.map(|h| &h.engine_video_encode),
                5,
            ),
        ];

        for (idx, (label, pct, ring, slot)) in engines.into_iter().enumerate() {
            let col = idx % 2;
            let row = idx / 2;
            let cr = Rect::new(
                px + col as f32 * (card_w + gap_h),
                top_y + row as f32 * (eng_row_h + gap_v),
                card_w,
                eng_row_h,
            );
            widgets::draw_card_frame(&self.painter, cr, 10.0, t.panel, t.border);
            self.painter.draw_text(
                label,
                Rect::new(cr.x + 12.0, cr.y + 8.0, (cr.w - 84.0).max(40.0), 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
            let pct_txt = if active_gpu.is_none()
                && state
                    .latest
                    .as_ref()
                    .is_some_and(|x| x.summary.telemetry_pending || x.summary.gpu_pending)
            {
                "—"
            } else {
                format_text(&mut self.fmt_buf, format_args!("{:.1}%", Fixed::new(pct)))
            };
            self.painter.draw_text(
                pct_txt,
                Rect::new(cr.x + cr.w - 72.0, cr.y + 8.0, 60.0, 16.0),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_1,
            );
            let plot_r = Rect::new(
                cr.x + 10.0,
                cr.y + 28.0,
                (cr.w - 20.0).max(16.0),
                (cr.h - 36.0).max(16.0),
            );
            let vals = ring.map_or(&[][..], |r| r.copy_values(&mut series_buf));
            self.painter.draw_area_chart(
                slot,
                rev_base.wrapping_add(slot as u64),
                plot_r,
                vals,
                100.0,
                ChartColors {
                    stroke: gpu_col,
                    fill: gpu_fill,
                    grid: t.border,
                },
            );
        }

        // 2-column Memory Mini-Charts (Dedicated & Shared GPU Memory)
        let mem_y = top_y + eng_row_h * 2.0 + gap_v * 2.0;
        let ded_used = active_gpu
            .map(|g| g.vram_used_bytes)
            .or_else(|| summary.map(|s| s.gpu_vram_used_bytes))
            .unwrap_or(0);
        let ded_total = active_gpu
            .map(|g| g.vram_total_bytes)
            .or_else(|| summary.map(|s| s.gpu_vram_total_bytes))
            .unwrap_or(0);
        let shared_used = active_gpu
            .map(|g| g.shared_vram_used_bytes)
            .or_else(|| summary.map(|s| s.gpu_shared_vram_used_bytes))
            .unwrap_or(0);
        let shared_total = active_gpu.map_or(0, |g| g.shared_vram_total_bytes);

        let ded_ratio = if ded_total > 0 {
            (ded_used as f64 / ded_total as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        self.gpu_vram_target = ded_ratio;
        if !self.gpu_vram_initialized {
            self.anim_gpu_vram = ded_ratio;
            self.gpu_vram_initialized = true;
        }

        let mem_cards: [(
            &'static str,
            u64,
            u64,
            Option<&velt_state::RingBuffer<60>>,
            usize,
        ); 2] = [
            (
                p.gpu_dedicated_mem,
                ded_used,
                ded_total,
                detail.map(|h| &h.dedicated_vram_pct),
                6,
            ),
            (
                p.gpu_shared_mem,
                shared_used,
                shared_total,
                detail.map(|h| &h.shared_vram_pct),
                7,
            ),
        ];

        for (idx, (label, used, total, ring, slot)) in mem_cards.into_iter().enumerate() {
            let cr = Rect::new(px + idx as f32 * (card_w + gap_h), mem_y, card_w, mem_row_h);
            widgets::draw_card_frame(&self.painter, cr, 10.0, t.panel, t.border);
            let title_w = ((cr.w - 24.0) * 0.48).max(40.0);
            let val_w = ((cr.w - 24.0) * 0.52).max(40.0);
            self.painter.draw_text(
                label,
                Rect::new(cr.x + 12.0, cr.y + 8.0, title_w, 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
            self.fmt_buf.clear();
            if total > 0 {
                write_mem_unit(&mut self.fmt_buf, used, self.byte_unit);
                self.fmt_buf.push_str(" / ");
                write_mem_unit(&mut self.fmt_buf, total, self.byte_unit);
            } else if active_gpu.is_some() || used > 0 {
                write_mem_unit(&mut self.fmt_buf, used, self.byte_unit);
            } else {
                self.fmt_buf.push('—');
            }
            self.painter.draw_text(
                &self.fmt_buf,
                Rect::new(cr.x + cr.w - 12.0 - val_w, cr.y + 8.0, val_w, 16.0),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_1,
            );
            let plot_r = Rect::new(
                cr.x + 10.0,
                cr.y + 28.0,
                (cr.w - 20.0).max(16.0),
                (cr.h - if idx == 0 { 44.0 } else { 36.0 }).max(16.0),
            );
            let vals = ring.map_or(&[][..], |r| r.copy_values(&mut series_buf));
            self.painter.draw_area_chart(
                slot,
                rev_base.wrapping_add(slot as u64),
                plot_r,
                vals,
                100.0,
                ChartColors {
                    stroke: mem_col,
                    fill: mem_fill,
                    grid: t.border,
                },
            );
            if idx == 0 && total > 0 {
                let vbar = Rect::new(
                    cr.x + 12.0,
                    cr.y + cr.h - 10.0,
                    (cr.w - 24.0).max(12.0),
                    3.0,
                );
                self.painter.fill_rounded_rect(vbar, 1.5, &t.track);
                let frac = self.anim_gpu_vram.clamp(0.0, 1.0);
                if frac > 0.005 {
                    self.painter.fill_rounded_rect(
                        Rect::new(vbar.x, vbar.y, (vbar.w * frac).max(3.0), vbar.h),
                        1.5,
                        &mem_col,
                    );
                }
            }
        }

        // Compact 2x5 Telemetry & Hardware Spec Grid Card
        let spec_y = mem_y + mem_row_h + gap_v;
        let spec_r = Rect::new(px, spec_y, pw, spec_h);
        widgets::draw_card_frame(&self.painter, spec_r, 10.0, t.panel, t.border);
        let mid_y = spec_r.y + spec_r.h * 0.5;
        self.painter.draw_line(
            spec_r.x + 14.0,
            mid_y,
            spec_r.x + spec_r.w - 14.0,
            mid_y,
            1.0,
            &t.border,
        );

        let inner_w = (spec_r.w - 28.0).max(0.0);
        // Weighted columns: wider slots for Power / Driver Version / DirectX / Memory Clock.
        let col_w = [
            inner_w * 0.21,
            inner_w * 0.21,
            inner_w * 0.20,
            inner_w * 0.19,
            inner_w * 0.19,
        ];
        let mut col_x = [0.0f32; 5];
        let mut acc = spec_r.x + 14.0;
        for (i, &w) in col_w.iter().enumerate() {
            col_x[i] = acc;
            acc += w;
        }
        let row_h = spec_r.h * 0.5;
        let lbl_dy = if compact_v { 7.0 } else { 10.0 };
        let val_dy = if compact_v { 23.0 } else { 29.0 };
        let val_style = if compact_v {
            FontStyle::SmallMono
        } else {
            FontStyle::Mono
        };

        let labels: [&'static str; 10] = [
            p.gpu_spec_temp,
            p.gpu_spec_max_temp,
            p.gpu_spec_core_clock,
            p.gpu_spec_max_clock,
            p.gpu_spec_mem_clock,
            p.gpu_spec_power,
            p.gpu_spec_driver_ver,
            p.gpu_spec_driver_date,
            p.gpu_spec_directx,
            p.gpu_spec_engines,
        ];

        for (idx, label) in labels.into_iter().enumerate() {
            let col = idx % 5;
            let row = idx / 5;
            let cx = col_x[col];
            let cy = spec_r.y + row as f32 * row_h;
            let cell_w = (col_w[col] - 8.0).max(24.0);
            self.painter.draw_text(
                label,
                Rect::new(cx, cy + lbl_dy, cell_w, 15.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            let val_txt: &str = match idx {
                0 => match active_gpu.and_then(|g| g.temp_celsius) {
                    Some(temp) => format_text(&mut self.fmt_buf, format_args!("{temp} °C")),
                    None => "—",
                },
                1 => match active_gpu.and_then(|g| g.max_temp_celsius) {
                    Some(temp) => format_text(&mut self.fmt_buf, format_args!("{temp} °C")),
                    None => "—",
                },
                2 => match active_gpu.and_then(|g| g.core_clock_mhz) {
                    Some(mhz) => format_text(&mut self.fmt_buf, format_args!("{mhz} MHz")),
                    None => "—",
                },
                3 => match active_gpu.and_then(|g| g.max_core_clock_mhz) {
                    Some(mhz) => format_text(&mut self.fmt_buf, format_args!("{mhz} MHz")),
                    None => "—",
                },
                4 => match active_gpu.and_then(|g| g.memory_clock_mhz) {
                    Some(mhz) => format_text(&mut self.fmt_buf, format_args!("{mhz} MHz")),
                    None => "—",
                },
                5 => match (
                    active_gpu.and_then(|g| g.power_watts),
                    active_gpu.and_then(|g| g.power_limit_watts),
                ) {
                    (Some(w), Some(lim)) => format_text(
                        &mut self.fmt_buf,
                        format_args!("{:.0} W / {:.0} W", Fixed::new(w), Fixed::new(lim)),
                    ),
                    (Some(w), None) => {
                        format_text(&mut self.fmt_buf, format_args!("{:.0} W", Fixed::new(w)))
                    }
                    (None, Some(lim)) => format_text(
                        &mut self.fmt_buf,
                        format_args!("— / {:.0} W", Fixed::new(lim)),
                    ),
                    (None, None) => "—",
                },
                6 => active_gpu
                    .and_then(|g| g.driver_version.as_deref())
                    .unwrap_or("—"),
                7 => active_gpu
                    .and_then(|g| g.driver_date.as_deref())
                    .unwrap_or("—"),
                8 => active_gpu
                    .and_then(|g| g.directx_version.as_deref())
                    .unwrap_or("—"),
                _ => match active_gpu.map(|g| g.engine_count).filter(|&c| c > 0) {
                    Some(c) => format_text(&mut self.fmt_buf, format_args!("{c}")),
                    None => "—",
                },
            };
            self.painter.draw_text(
                val_txt,
                Rect::new(cx, cy + val_dy, cell_w, 20.0),
                val_style,
                TextAlign::Left,
                &t.text_1,
            );
        }
    }
}

fn cpu_kernel_user_breakdown(total_cpu_time: f32, kernel_cpu_time: f32) -> (f32, f32) {
    let total = if total_cpu_time.is_finite() {
        total_cpu_time.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let kernel = if kernel_cpu_time.is_finite() {
        let v = kernel_cpu_time.clamp(0.0, total);
        if v == 0.0 { 0.0 } else { v }
    } else {
        0.0
    };
    let user_raw = (total - kernel).max(0.0);
    let user = if user_raw == 0.0 { 0.0 } else { user_raw };
    (kernel, user)
}

fn cycle_overflow_disk_index(
    active_idx: Option<usize>,
    first_hidden: usize,
    total: usize,
) -> usize {
    if total == 0 {
        return 0;
    }
    let start = first_hidden.min(total - 1);
    match active_idx {
        Some(ai) if ai >= start && ai + 1 < total => ai + 1,
        Some(ai) if ai >= start && ai + 1 >= total => {
            if start == ai {
                0
            } else {
                start
            }
        }
        _ => start,
    }
}

#[cfg(test)]
#[path = "performance_tests.rs"]
mod tests;
