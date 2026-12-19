//! Direct2D floating performance window (`Compact`, `Card`, `Micro`) and borderless dual-row taskbar view.

use std::fmt;
use velt_core::{
    Fixed, METRIC_CPU, METRIC_DISK, METRIC_GPU, METRIC_MEM, METRIC_NET, METRIC_TEMP,
    MonitorMetrics, NetSpeedOrder, PillSurface, TaskbarLayoutMode, WidgetDensity, WidgetMetric,
    WidgetMetricOrder,
};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::painter::{FontStyle, Painter, Rect, RenderPreference, TextAlign};
use crate::theme::{MetricKind, Theme, ThemeMode};

pub const PILL_COMPACT_H: f32 = 42.0;
pub const PILL_CARD_H: f32 = 128.0;
pub const PILL_MICRO_H: f32 = 28.0;
pub const PILL_RING_W: f32 = 192.0;
pub const PILL_RING_H: f32 = 148.0;
pub const TASKBAR_BAND_H: f32 = 36.0;

const TASKBAR_PAD_LEFT: f32 = 8.0;
const TASKBAR_PAD_RIGHT: f32 = 10.0;
const TASKBAR_BRAND_BADGE_W: f32 = 18.0;
const TASKBAR_BRAND_DIV_W: f32 = 9.0;
const TASKBAR_LEADING_W: f32 = TASKBAR_PAD_LEFT + TASKBAR_BRAND_BADGE_W + TASKBAR_BRAND_DIV_W;
const TASKBAR_DUAL_LEADING_W: f32 = 28.0;
const TASKBAR_SEP_W: f32 = 10.0;
const TASKBAR_BAR_METRIC_W: f32 = 68.0;
const TASKBAR_STACK_METRIC_W: f32 = 46.0;
const TASKBAR_PAIR_COL_W: f32 = 68.0;
const TASKBAR_NET_COL_W: f32 = 68.0;
const TASKBAR_TRAY_BADGE_W: f32 = 20.0;
const TASKBAR_SPLIT_GAP: f32 = 8.0;
const TASKBAR_SPLIT_POD_PAD_X: f32 = 8.0;
const TASKBAR_VERTICAL_W: f32 = 60.0;
const TASKBAR_LABEL_W: f32 = 30.0;
#[cfg(test)]
const TASKBAR_PCT_W: f32 = 38.0;

#[inline(never)]
fn fmt_pill_pct<'a>(
    buf: &'a mut String,
    prefix: &str,
    val: impl Into<Option<u8>>,
    pad2: bool,
) -> &'a str {
    buf.clear();
    buf.push_str(prefix);
    let Some(val) = val.into() else {
        buf.push('—');
        return buf;
    };
    if val >= 100 {
        buf.push((b'0' + val / 100) as char);
        buf.push((b'0' + (val / 10) % 10) as char);
        buf.push((b'0' + val % 10) as char);
    } else if val >= 10 {
        buf.push((b'0' + val / 10) as char);
        buf.push((b'0' + val % 10) as char);
    } else {
        if pad2 {
            buf.push(' ');
        }
        buf.push((b'0' + val) as char);
    }
    buf.push('%');
    buf
}

fn npu_label(buf: &mut String, sample: Option<f32>, compact: bool) -> &str {
    // Missing telemetry is not an idle device. Keep this slot stable while
    // the sampler is starting, and when a previously sampled device vanishes.
    let Some(pct) = sample.filter(|v| v.is_finite() && *v >= 0.0) else {
        return if compact { "N —" } else { "—" };
    };
    fmt_pill_pct(
        buf,
        if compact { "N " } else { "" },
        pct.round().min(100.0) as u8,
        compact,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillStyle {
    Compact = 0,
    Card = 1,
    Micro = 2,
    Ring = 3,
}

impl PillStyle {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Card,
            2 => Self::Micro,
            3 => Self::Ring,
            _ => Self::Compact,
        }
    }

    pub fn label(self) -> &'static str {
        let s = &velt_core::i18n::strings().ui_pill;
        match self {
            Self::Compact => s.style_compact,
            Self::Card => s.style_card,
            Self::Micro => s.style_micro,
            Self::Ring => s.style_ring,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PillDisplayConfig {
    pub style: PillStyle,
    pub surface: PillSurface,
    pub byte_unit: velt_core::ByteUnit,
    pub metrics: MonitorMetrics,
    pub show_bars: bool,
    pub net_speed_order: NetSpeedOrder,
    pub metric_order: WidgetMetricOrder,
    pub density: WidgetDensity,
    pub opacity_pct: u8,
    pub show_labels: bool,
}

impl Default for PillDisplayConfig {
    fn default() -> Self {
        Self {
            style: PillStyle::Compact,
            surface: PillSurface::FollowTheme,
            byte_unit: velt_core::ByteUnit::Legacy,
            metrics: MonitorMetrics::DEFAULT_FLOATING,
            show_bars: true,
            net_speed_order: NetSpeedOrder::UploadTop,
            metric_order: WidgetMetricOrder::default(),
            density: WidgetDensity::Standard,
            opacity_pct: 100,
            show_labels: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskbarDisplayConfig {
    pub byte_unit: velt_core::ByteUnit,
    pub metrics: MonitorMetrics,
    pub layout_mode: TaskbarLayoutMode,
    pub show_tray_preview: bool,
    pub vertical: bool,
    pub dark_taskbar: bool,
    pub net_speed_order: NetSpeedOrder,
    pub metric_order: WidgetMetricOrder,
    pub density: WidgetDensity,
    pub opacity_pct: u8,
    pub show_labels: bool,
    pub font_scale_pct: u8,
}

impl Default for TaskbarDisplayConfig {
    fn default() -> Self {
        Self {
            byte_unit: velt_core::ByteUnit::Legacy,
            metrics: MonitorMetrics::DEFAULT_TASKBAR,
            layout_mode: TaskbarLayoutMode::CompactSingle,
            show_tray_preview: false,
            vertical: false,
            dark_taskbar: true,
            net_speed_order: NetSpeedOrder::UploadTop,
            metric_order: WidgetMetricOrder::default(),
            density: WidgetDensity::Standard,
            opacity_pct: 100,
            show_labels: true,
            font_scale_pct: 100,
        }
    }
}

#[derive(Clone, Copy)]
struct TaskbarMetricsSpec {
    band_h: f32,
    sep_w: f32,
    bar_w: f32,
    stack_w: f32,
    pair_w: f32,
    net_w: f32,
    label_w: f32,
    line_h: f32,
}

fn taskbar_spec(
    density: WidgetDensity,
    show_labels: bool,
    font_scale_pct: u8,
) -> TaskbarMetricsSpec {
    let fs = (font_scale_pct.clamp(85, 160) as f32) / 100.0;
    let (base_band_h, sep_w, bar_lbl, stack_lbl, pair_lbl, net_w, label_w) = match density {
        WidgetDensity::Compact => (32.0, 8.0, 62.0, 42.0, 62.0, 64.0, 28.0),
        WidgetDensity::Standard => (
            TASKBAR_BAND_H,
            TASKBAR_SEP_W,
            TASKBAR_BAR_METRIC_W,
            TASKBAR_STACK_METRIC_W,
            TASKBAR_PAIR_COL_W,
            TASKBAR_NET_COL_W,
            TASKBAR_LABEL_W,
        ),
        WidgetDensity::Comfortable => (40.0, 12.0, 74.0, 52.0, 74.0, 74.0, 32.0),
    };
    let (bar_w, stack_w, pair_w) = if show_labels {
        (bar_lbl, stack_lbl, pair_lbl)
    } else {
        match density {
            WidgetDensity::Compact => (40.0, 36.0, 40.0),
            WidgetDensity::Standard => (42.0, 38.0, 42.0),
            WidgetDensity::Comfortable => (48.0, 42.0, 48.0),
        }
    };
    let band_h = if fs > 1.0 {
        (base_band_h * (1.0 + (fs - 1.0) * 0.45)).round().min(44.0)
    } else {
        base_band_h
    };
    TaskbarMetricsSpec {
        band_h,
        sep_w,
        bar_w: (bar_w * fs).round(),
        stack_w: (stack_w * fs).round(),
        pair_w: (pair_w * fs).round(),
        net_w: (net_w * fs).round(),
        label_w: (label_w * fs).round(),
        line_h: (16.0 * fs).round().max(14.0),
    }
}

fn vertical_taskbar_spec_scaled(density: WidgetDensity, font_scale_pct: u8) -> VerticalTaskbarSpec {
    let fs = (font_scale_pct.clamp(85, 160) as f32) / 100.0;
    let base = vertical_taskbar_spec(density);
    VerticalTaskbarSpec {
        width: (base.width * fs).round(),
        pad_y: base.pad_y,
        gap: base.gap,
        scalar_label_h: (base.scalar_label_h * fs).round(),
        scalar_nolabel_h: (base.scalar_nolabel_h * fs).round(),
        net_h: (base.net_h * fs).round(),
    }
}

fn taskbar_effective_layout_mode(cfg: &TaskbarDisplayConfig, avail_h: f32) -> TaskbarLayoutMode {
    if cfg.vertical {
        return cfg.layout_mode;
    }
    if cfg.layout_mode == TaskbarLayoutMode::DualRow {
        let fs = (cfg.font_scale_pct.clamp(85, 160) as f32) / 100.0;
        let two_row_min_h = (14.5 * fs).max(12.0) * 2.0 + 4.0;
        if avail_h + 0.5 < two_row_min_h {
            return TaskbarLayoutMode::CompactSingle;
        }
    }
    cfg.layout_mode
}

fn taskbar_should_use_constrained(
    cfg: &TaskbarDisplayConfig,
    has_gpu_sample: bool,
    has_disk_sample: bool,
    w: f32,
    h: f32,
) -> bool {
    if cfg.vertical {
        let ideal = taskbar_dimensions(cfg, has_gpu_sample, has_disk_sample);
        return w + 0.5 < ideal.0 || h + 0.5 < ideal.1;
    }
    if h + 0.5 < 28.0 {
        return true;
    }
    let effective_mode = taskbar_effective_layout_mode(cfg, h);
    let effective_cfg = TaskbarDisplayConfig {
        layout_mode: effective_mode,
        ..*cfg
    };
    let ideal = taskbar_dimensions(&effective_cfg, has_gpu_sample, has_disk_sample);
    w + 0.5 < ideal.0
}

fn fmt_pill_temp<'a>(
    buf: &'a mut String,
    prefix: &str,
    temp_celsius: Option<u32>,
    suffix: &str,
) -> &'a str {
    match temp_celsius {
        Some(temp) => crate::format_text(buf, format_args!("{prefix}{temp}{suffix}")),
        None => crate::format_text(buf, format_args!("{prefix}—")),
    }
}

const fn pill_compact_metric_w(
    metric: WidgetMetric,
    density: WidgetDensity,
    show_labels: bool,
) -> f32 {
    match (metric, density, show_labels) {
        (WidgetMetric::Cpu | WidgetMetric::Memory, WidgetDensity::Compact, true) => 60.0,
        (WidgetMetric::Cpu | WidgetMetric::Memory, WidgetDensity::Standard, true) => 66.0,
        (WidgetMetric::Cpu | WidgetMetric::Memory, WidgetDensity::Comfortable, true) => 74.0,
        (WidgetMetric::Cpu | WidgetMetric::Memory, WidgetDensity::Compact, false) => 38.0,
        (WidgetMetric::Cpu | WidgetMetric::Memory, WidgetDensity::Standard, false) => 42.0,
        (WidgetMetric::Cpu | WidgetMetric::Memory, WidgetDensity::Comfortable, false) => 48.0,
        (WidgetMetric::Network, WidgetDensity::Compact, _) => 72.0,
        (WidgetMetric::Network, WidgetDensity::Standard, _) => 78.0,
        (WidgetMetric::Network, WidgetDensity::Comfortable, _) => 84.0,
        (WidgetMetric::Gpu | WidgetMetric::Npu, WidgetDensity::Compact, true) => 40.0,
        (WidgetMetric::Gpu | WidgetMetric::Npu, WidgetDensity::Standard, true) => 44.0,
        (WidgetMetric::Gpu | WidgetMetric::Npu, WidgetDensity::Comfortable, true) => 50.0,
        (WidgetMetric::Gpu | WidgetMetric::Npu, WidgetDensity::Compact, false) => 34.0,
        (WidgetMetric::Gpu | WidgetMetric::Npu, WidgetDensity::Standard, false) => 38.0,
        (WidgetMetric::Gpu | WidgetMetric::Npu, WidgetDensity::Comfortable, false) => 42.0,
        (WidgetMetric::Disk, WidgetDensity::Compact, true) => 46.0,
        (WidgetMetric::Disk, WidgetDensity::Standard, true) => 52.0,
        (WidgetMetric::Disk, WidgetDensity::Comfortable, true) => 58.0,
        (WidgetMetric::Disk, WidgetDensity::Compact, false) => 34.0,
        (WidgetMetric::Disk, WidgetDensity::Standard, false) => 38.0,
        (WidgetMetric::Disk, WidgetDensity::Comfortable, false) => 42.0,
        (WidgetMetric::Temperature, WidgetDensity::Compact, _) => 36.0,
        (WidgetMetric::Temperature, WidgetDensity::Standard, _) => 42.0,
        (WidgetMetric::Temperature, WidgetDensity::Comfortable, _) => 46.0,
    }
}

const fn pill_micro_metric_w(
    metric: WidgetMetric,
    density: WidgetDensity,
    show_labels: bool,
) -> f32 {
    match (metric, density, show_labels) {
        (WidgetMetric::Network, WidgetDensity::Compact, _) => 96.0,
        (WidgetMetric::Network, WidgetDensity::Standard, _) => 104.0,
        (WidgetMetric::Network, WidgetDensity::Comfortable, _) => 112.0,
        (WidgetMetric::Temperature, WidgetDensity::Compact, _) => 34.0,
        (WidgetMetric::Temperature, WidgetDensity::Standard, _) => 38.0,
        (WidgetMetric::Temperature, WidgetDensity::Comfortable, _) => 42.0,
        (_, WidgetDensity::Compact, true) => 42.0,
        (_, WidgetDensity::Standard, true) => 46.0,
        (_, WidgetDensity::Comfortable, true) => 52.0,
        (_, WidgetDensity::Compact, false) => 30.0,
        (_, WidgetDensity::Standard, false) => 34.0,
        (_, WidgetDensity::Comfortable, false) => 38.0,
    }
}

const fn pill_sep_w(density: WidgetDensity) -> f32 {
    match density {
        WidgetDensity::Compact => 8.0,
        WidgetDensity::Standard => 10.0,
        WidgetDensity::Comfortable => 12.0,
    }
}

const fn pill_compact_h(density: WidgetDensity) -> f32 {
    match density {
        WidgetDensity::Compact => 36.0,
        WidgetDensity::Standard => PILL_COMPACT_H,
        WidgetDensity::Comfortable => 48.0,
    }
}

const fn pill_micro_h(density: WidgetDensity) -> f32 {
    match density {
        WidgetDensity::Compact => 24.0,
        WidgetDensity::Standard => PILL_MICRO_H,
        WidgetDensity::Comfortable => 32.0,
    }
}

type NetRatePair = ((&'static str, Option<u64>), (&'static str, Option<u64>));

const fn net_pair_order(
    order: NetSpeedOrder,
    rx_bps: Option<u64>,
    tx_bps: Option<u64>,
) -> NetRatePair {
    match order {
        NetSpeedOrder::UploadTop => (("↑", tx_bps), ("↓", rx_bps)),
        NetSpeedOrder::DownloadTop => (("↓", rx_bps), ("↑", tx_bps)),
    }
}

fn pill_metric_enabled(
    cfg: &PillDisplayConfig,
    metric: WidgetMetric,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> bool {
    if !cfg.metrics.has(metric.bit()) {
        return false;
    }
    match metric {
        WidgetMetric::Gpu => has_gpu_sample,
        WidgetMetric::Disk => has_disk_sample,
        _ => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarColumn {
    Pair(u8, Option<u8>),
    Net,
}

impl TaskbarColumn {
    pub const fn width(self) -> f32 {
        match self {
            Self::Pair(_, _) => TASKBAR_PAIR_COL_W,
            Self::Net => TASKBAR_NET_COL_W,
        }
    }
}

/// Packs enabled metrics into compact dual-row columns without heap allocation.
pub fn taskbar_columns(
    metrics: MonitorMetrics,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> ([Option<TaskbarColumn>; 4], usize) {
    taskbar_columns_ordered(
        metrics,
        WidgetMetricOrder::default(),
        has_gpu_sample,
        has_disk_sample,
    )
}

/// Packs enabled metrics into compact dual-row columns respecting `metric_order` without heap allocation.
pub fn taskbar_columns_ordered(
    metrics: MonitorMetrics,
    metric_order: WidgetMetricOrder,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> ([Option<TaskbarColumn>; 4], usize) {
    let mut cols = [None; 4];
    let mut count = 0usize;
    let mut pending_scalar: Option<u8> = None;

    for &metric in metric_order.as_slice() {
        if !metrics.has(metric.bit()) {
            continue;
        }
        match metric {
            WidgetMetric::Cpu | WidgetMetric::Memory => {
                let bit = metric.bit();
                if let Some(first) = pending_scalar.take() {
                    if count < cols.len() {
                        cols[count] = Some(TaskbarColumn::Pair(first, Some(bit)));
                        count += 1;
                    }
                } else {
                    pending_scalar = Some(bit);
                }
            }
            WidgetMetric::Gpu if has_gpu_sample => {
                if let Some(first) = pending_scalar.take() {
                    if count < cols.len() {
                        cols[count] = Some(TaskbarColumn::Pair(first, Some(METRIC_GPU)));
                        count += 1;
                    }
                } else {
                    pending_scalar = Some(METRIC_GPU);
                }
            }
            WidgetMetric::Disk if has_disk_sample => {
                if let Some(first) = pending_scalar.take() {
                    if count < cols.len() {
                        cols[count] = Some(TaskbarColumn::Pair(first, Some(METRIC_DISK)));
                        count += 1;
                    }
                } else {
                    pending_scalar = Some(METRIC_DISK);
                }
            }
            WidgetMetric::Network => {
                if let Some(first) = pending_scalar.take()
                    && count < cols.len()
                {
                    cols[count] = Some(TaskbarColumn::Pair(first, None));
                    count += 1;
                }
                if count < cols.len() {
                    cols[count] = Some(TaskbarColumn::Net);
                    count += 1;
                }
            }
            _ => {}
        }
    }
    if let Some(first) = pending_scalar
        && count < cols.len()
    {
        cols[count] = Some(TaskbarColumn::Pair(first, None));
        count += 1;
    }
    (cols, count)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarSegmentKind {
    Cpu,
    Mem,
    Net,
    Gpu,
    Disk,
}

impl TaskbarSegmentKind {
    pub const fn width(self) -> f32 {
        match self {
            Self::Cpu | Self::Mem => TASKBAR_BAR_METRIC_W,
            Self::Net => TASKBAR_NET_COL_W,
            Self::Gpu | Self::Disk => TASKBAR_STACK_METRIC_W,
        }
    }

    const fn width_with_spec(self, spec: TaskbarMetricsSpec) -> f32 {
        match self {
            Self::Cpu | Self::Mem => spec.bar_w,
            Self::Net => spec.net_w,
            Self::Gpu | Self::Disk => spec.stack_w,
        }
    }
}

/// Returns enabled horizontal taskbar segments in display order without heap allocation.
pub fn taskbar_compact_segments(
    metrics: MonitorMetrics,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> ([Option<TaskbarSegmentKind>; 5], usize) {
    taskbar_compact_segments_ordered(
        metrics,
        WidgetMetricOrder::default(),
        has_gpu_sample,
        has_disk_sample,
    )
}

/// Returns enabled horizontal taskbar segments strictly following `metric_order` without heap allocation.
pub fn taskbar_compact_segments_ordered(
    metrics: MonitorMetrics,
    metric_order: WidgetMetricOrder,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> ([Option<TaskbarSegmentKind>; 5], usize) {
    let mut segs = [None; 5];
    let mut n = 0usize;
    for &metric in metric_order.as_slice() {
        if !metrics.has(metric.bit()) || n >= segs.len() {
            continue;
        }
        let kind = match metric {
            WidgetMetric::Cpu => Some(TaskbarSegmentKind::Cpu),
            WidgetMetric::Memory => Some(TaskbarSegmentKind::Mem),
            WidgetMetric::Network => Some(TaskbarSegmentKind::Net),
            WidgetMetric::Gpu if has_gpu_sample => Some(TaskbarSegmentKind::Gpu),
            WidgetMetric::Disk if has_disk_sample => Some(TaskbarSegmentKind::Disk),
            _ => None,
        };
        if let Some(seg) = kind {
            segs[n] = Some(seg);
            n += 1;
        }
    }
    (segs, n)
}

#[derive(Clone, Copy)]
pub(crate) struct VerticalTaskbarSpec {
    pub width: f32,
    pub pad_y: f32,
    pub gap: f32,
    pub scalar_label_h: f32,
    pub scalar_nolabel_h: f32,
    pub net_h: f32,
}

pub(crate) const fn vertical_taskbar_spec(density: WidgetDensity) -> VerticalTaskbarSpec {
    match density {
        WidgetDensity::Compact => VerticalTaskbarSpec {
            width: 54.0,
            pad_y: 4.0,
            gap: 4.0,
            scalar_label_h: 22.0,
            scalar_nolabel_h: 16.0,
            net_h: 26.0,
        },
        WidgetDensity::Standard => VerticalTaskbarSpec {
            width: TASKBAR_VERTICAL_W,
            pad_y: 5.0,
            gap: 6.0,
            scalar_label_h: 26.0,
            scalar_nolabel_h: 18.0,
            net_h: 30.0,
        },
        WidgetDensity::Comfortable => VerticalTaskbarSpec {
            width: 68.0,
            pad_y: 6.0,
            gap: 8.0,
            scalar_label_h: 30.0,
            scalar_nolabel_h: 22.0,
            net_h: 34.0,
        },
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CardLayoutSpec {
    pub w: f32,
    pub h: f32,
    pub pod_y: f32,
    pub pod_h: f32,
    pub foot_y: f32,
    pub foot_text_y: f32,
    pub foot_text_h: f32,
}

pub(crate) const fn card_layout_spec(density: WidgetDensity) -> CardLayoutSpec {
    match density {
        WidgetDensity::Compact => CardLayoutSpec {
            w: 278.0,
            h: 122.0,
            pod_y: 34.0,
            pod_h: 52.0,
            foot_y: 92.0,
            foot_text_y: 97.0,
            foot_text_h: 18.0,
        },
        WidgetDensity::Standard => CardLayoutSpec {
            w: 296.0,
            h: PILL_CARD_H,
            pod_y: 36.0,
            pod_h: 58.0,
            foot_y: 100.0,
            foot_text_y: 105.0,
            foot_text_h: 18.0,
        },
        WidgetDensity::Comfortable => CardLayoutSpec {
            w: 316.0,
            h: 138.0,
            pod_y: 38.0,
            pod_h: 62.0,
            foot_y: 108.0,
            foot_text_y: 113.0,
            foot_text_h: 18.0,
        },
    }
}

pub fn taskbar_dimensions(
    cfg: &TaskbarDisplayConfig,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> (f32, f32) {
    let spec = taskbar_spec(cfg.density, cfg.show_labels, cfg.font_scale_pct);
    if cfg.vertical {
        let vspec = vertical_taskbar_spec_scaled(cfg.density, cfg.font_scale_pct);
        let mut h = vspec.pad_y * 2.0;
        let mut segs = 0;
        let scalar_h = if cfg.show_labels {
            vspec.scalar_label_h
        } else {
            vspec.scalar_nolabel_h
        };
        let net_h = vspec.net_h;
        for &metric in cfg.metric_order.as_slice() {
            let (avail, seg_h) = match metric {
                WidgetMetric::Cpu | WidgetMetric::Memory => (true, scalar_h),
                WidgetMetric::Network => (true, net_h),
                WidgetMetric::Gpu => (has_gpu_sample, scalar_h),
                WidgetMetric::Disk => (has_disk_sample, scalar_h),
                _ => (false, 0.0),
            };
            if cfg.metrics.has(metric.bit()) && avail {
                h += seg_h;
                segs += 1;
            }
        }
        if segs == 0 {
            h += 24.0;
        } else {
            h += (segs - 1) as f32 * vspec.gap;
        }
        return (vspec.width, h.max(44.0));
    }

    match cfg.layout_mode {
        TaskbarLayoutMode::CompactSingle => {
            let (segs, count) = taskbar_compact_segments_ordered(
                cfg.metrics,
                cfg.metric_order,
                has_gpu_sample,
                has_disk_sample,
            );
            if count == 0 {
                let extra = if cfg.show_tray_preview {
                    spec.sep_w + TASKBAR_TRAY_BADGE_W
                } else {
                    0.0
                };
                return (68.0 + extra, spec.band_h);
            }
            let mut w = TASKBAR_LEADING_W + (count - 1) as f32 * spec.sep_w + TASKBAR_PAD_RIGHT;
            for seg in segs.into_iter().take(count).flatten() {
                w += seg.width_with_spec(spec);
            }
            if cfg.show_tray_preview {
                w += spec.sep_w + TASKBAR_TRAY_BADGE_W;
            }
            (w, spec.band_h)
        }
        TaskbarLayoutMode::DualRow => {
            let (cols, count) = taskbar_columns_ordered(
                cfg.metrics,
                cfg.metric_order,
                has_gpu_sample,
                has_disk_sample,
            );
            if count == 0 {
                let extra = if cfg.show_tray_preview {
                    spec.sep_w + TASKBAR_TRAY_BADGE_W
                } else {
                    0.0
                };
                return (68.0 + extra, spec.band_h);
            }
            let mut w =
                TASKBAR_DUAL_LEADING_W + (count - 1) as f32 * spec.sep_w + TASKBAR_PAD_RIGHT;
            for col in cols.into_iter().take(count).flatten() {
                w += match col {
                    TaskbarColumn::Pair(_, _) => spec.pair_w,
                    TaskbarColumn::Net => spec.net_w,
                };
            }
            if cfg.show_tray_preview {
                w += spec.sep_w + TASKBAR_TRAY_BADGE_W;
            }
            (w, spec.band_h)
        }
        TaskbarLayoutMode::SplitDual => {
            let (segs, count) = taskbar_compact_segments_ordered(
                cfg.metrics,
                cfg.metric_order,
                has_gpu_sample,
                has_disk_sample,
            );
            if count == 0 {
                let extra = if cfg.show_tray_preview {
                    spec.sep_w + TASKBAR_TRAY_BADGE_W
                } else {
                    0.0
                };
                return (68.0 + extra, spec.band_h);
            }
            let mut w = TASKBAR_LEADING_W;
            let mut has_net = false;
            let mut prev_is_net: Option<bool> = None;
            for seg in segs.into_iter().take(count).flatten() {
                let is_net = seg == TaskbarSegmentKind::Net;
                if let Some(prev) = prev_is_net {
                    w += if prev || is_net {
                        TASKBAR_SPLIT_GAP
                    } else {
                        spec.sep_w
                    };
                }
                if is_net {
                    has_net = true;
                    w += spec.net_w + TASKBAR_SPLIT_POD_PAD_X * 2.0;
                } else {
                    w += seg.width_with_spec(spec);
                }
                prev_is_net = Some(is_net);
            }
            if cfg.show_tray_preview {
                w += TASKBAR_SPLIT_GAP + TASKBAR_TRAY_BADGE_W;
            }
            w += if has_net || cfg.show_tray_preview {
                8.0
            } else {
                TASKBAR_PAD_RIGHT
            };
            (w, spec.band_h)
        }
    }
}

pub fn pill_dimensions(
    cfg: &PillDisplayConfig,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> (f32, f32) {
    let sep_w = pill_sep_w(cfg.density);
    match cfg.style {
        PillStyle::Compact => {
            let chrome = match cfg.density {
                WidgetDensity::Compact => 62.0,
                WidgetDensity::Standard => 68.0,
                WidgetDensity::Comfortable => 74.0,
            };
            let mut w = chrome;
            let mut segs = 0usize;
            for &metric in cfg.metric_order.as_slice() {
                if pill_metric_enabled(cfg, metric, has_gpu_sample, has_disk_sample) {
                    w += pill_compact_metric_w(metric, cfg.density, cfg.show_labels);
                    segs += 1;
                }
            }
            if segs == 0 {
                w += 72.0;
            } else {
                w += (segs - 1) as f32 * sep_w;
            }
            (w.max(128.0), pill_compact_h(cfg.density))
        }
        PillStyle::Card => {
            let cspec = card_layout_spec(cfg.density);
            (cspec.w, cspec.h)
        }
        PillStyle::Micro => {
            let mut w = 26.0;
            let mut segs = 0usize;
            for &metric in cfg.metric_order.as_slice() {
                if pill_metric_enabled(cfg, metric, has_gpu_sample, has_disk_sample) {
                    w += pill_micro_metric_w(metric, cfg.density, cfg.show_labels);
                    segs += 1;
                }
            }
            if segs == 0 {
                w += 64.0;
            } else {
                w += (segs - 1) as f32 * sep_w;
            }
            (w.max(96.0), pill_micro_h(cfg.density))
        }
        PillStyle::Ring => match cfg.density {
            WidgetDensity::Compact => (180.0, 140.0),
            WidgetDensity::Standard => (PILL_RING_W, PILL_RING_H),
            WidgetDensity::Comfortable => (206.0, 156.0),
        },
    }
}

fn threshold_color_for_bit(theme: &Theme, bit: u8, pct: f32, normal: D2D1_COLOR_F) -> D2D1_COLOR_F {
    match bit {
        METRIC_CPU => crate::components::widgets::threshold_cpu_color(theme, pct, normal),
        METRIC_MEM => crate::components::widgets::threshold_mem_color(theme, pct, normal),
        _ => normal,
    }
}

fn color_eq(a: D2D1_COLOR_F, b: D2D1_COLOR_F) -> bool {
    a.r == b.r && a.g == b.g && a.b == b.b && a.a == b.a
}

fn status_severity(theme: &Theme, c: D2D1_COLOR_F) -> u8 {
    if color_eq(c, theme.danger) {
        2
    } else if color_eq(c, theme.amber) {
        1
    } else {
        0
    }
}

pub fn status_dot_color(theme: &Theme, cpu_pct: f32, mem_pct: f32) -> D2D1_COLOR_F {
    let cpu_col = crate::components::widgets::threshold_cpu_color(theme, cpu_pct, theme.accent);
    let mem_col = crate::components::widgets::threshold_mem_color(theme, mem_pct, theme.accent);
    if status_severity(theme, mem_col) > status_severity(theme, cpu_col) {
        mem_col
    } else {
        cpu_col
    }
}

#[derive(Clone, Copy)]
pub struct PillMetrics {
    pub cpu_pct: Option<f32>,
    pub mem_pct: f32,
    pub mem_used_bytes: u64,
    pub rx_bps: Option<u64>,
    pub tx_bps: Option<u64>,
    pub gpu_pct: Option<f32>,
    pub npu_pct: Option<f32>,
    pub disk_pct: Option<f32>,
    pub temp_celsius: Option<u32>,
    pub cpu_spark: [f32; 16],
}

fn resolve_pill_theme(base: &Theme, surface: PillSurface) -> Theme {
    match surface {
        PillSurface::FollowTheme => *base,
        PillSurface::Frosted => {
            let mut t = *base;
            if t.mode == ThemeMode::Light {
                t.panel = D2D1_COLOR_F {
                    r: 0.985,
                    g: 0.988,
                    b: 0.992,
                    a: 0.94,
                };
                t.subtle = D2D1_COLOR_F {
                    r: 0.945,
                    g: 0.953,
                    b: 0.965,
                    a: 0.90,
                };
            } else {
                t.panel = D2D1_COLOR_F {
                    r: 0.14,
                    g: 0.145,
                    b: 0.16,
                    a: 0.92,
                };
            }
            t
        }
        PillSurface::CarbonDark => {
            Theme::with_custom_accent(ThemeMode::Dark, base.accent_color, base.custom_accent_hex)
        }
    }
}

fn draw_velt_four_bars(painter: &Painter, x: f32, cy: f32, color: &D2D1_COLOR_F) {
    let heights = [4.0, 9.0, 6.0, 3.0];
    for (i, h) in heights.into_iter().enumerate() {
        painter.fill_rounded_rect(
            Rect::new(x + i as f32 * 2.6, cy - h * 0.5, 1.8, h),
            0.9,
            color,
        );
    }
}

fn draw_grip_dots(painter: &Painter, x: f32, cy: f32, color: &D2D1_COLOR_F) {
    for row in 0..3 {
        for col in 0..2 {
            painter.fill_circle(
                x + col as f32 * 3.0,
                cy - 3.0 + row as f32 * 3.0,
                0.95,
                color,
            );
        }
    }
}

fn draw_clean_sparkle(painter: &Painter, cx: f32, cy: f32, color: &D2D1_COLOR_F) {
    // 4-point sparkle star (diamond contour + axis rays) plus a small companion glint.
    let r = 4.6;
    let m = 1.45;
    let pts = [
        (cx, cy - r),
        (cx + m, cy - m),
        (cx + r, cy),
        (cx + m, cy + m),
        (cx, cy + r),
        (cx - m, cy + m),
        (cx - r, cy),
        (cx - m, cy - m),
    ];
    for i in 0..pts.len() {
        let (x0, y0) = pts[i];
        let (x1, y1) = pts[(i + 1) % pts.len()];
        painter.draw_line(x0, y0, x1, y1, 1.15, color);
    }
    painter.fill_circle(cx, cy, 1.25, color);
    painter.fill_circle(cx + 3.8, cy - 3.6, 0.9, color);
}

/// Renders any of the 4 floating widget styles into `rect` without heap allocation.
/// Shared by both the real floating window and the live preview stage in Settings.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub fn draw_floating_pill_widget(
    painter: &Painter,
    base_theme: &Theme,
    rect: Rect,
    cfg: &PillDisplayConfig,
    metrics: PillMetrics,
    disp_cpu: f32,
    disp_mem: f32,
    text_buf: &mut String,
    hover: Option<(f32, f32)>,
    clean_btn_out: Option<&mut Option<Rect>>,
) {
    let t = resolve_pill_theme(base_theme, cfg.surface);
    let cpu = disp_cpu.round().clamp(0.0, 100.0) as u8;
    let mem = disp_mem.round().clamp(0.0, 100.0) as u8;
    let w = rect.w;
    let h = rect.h;
    let ox = rect.x;
    let oy = rect.y;
    let radius = match cfg.style {
        PillStyle::Compact => h * 0.5,
        PillStyle::Card => 14.0,
        PillStyle::Micro => 8.0,
        PillStyle::Ring => 14.0,
    };
    let card = Rect::new(ox + 0.5, oy + 0.5, (w - 1.0).max(1.0), (h - 1.0).max(1.0));
    let mut panel_bg = t.panel;
    panel_bg.a *= cfg.opacity_pct.clamp(40, 100) as f32 / 100.0;
    painter.fill_rounded_rect(card, radius, &panel_bg);
    painter.stroke_rounded_rect(card, radius, 1.0, &t.border_strong);

    let cpu_col = t.metric_color(MetricKind::Cpu);
    let mem_col = t.metric_color(MetricKind::Memory);
    let gpu_col = t.metric_color(MetricKind::Gpu);
    let disk_col = t.metric_color(MetricKind::Disk);
    let npu_col = t.metric_color(MetricKind::Npu);
    let sep_w = pill_sep_w(cfg.density);
    let ((net_first_arrow, net_first_bps), (net_second_arrow, net_second_bps)) =
        net_pair_order(cfg.net_speed_order, metrics.rx_bps, metrics.tx_bps);

    match cfg.style {
        PillStyle::Compact => {
            let lead_pad = match cfg.density {
                WidgetDensity::Compact => 9.0,
                WidgetDensity::Standard => 11.0,
                WidgetDensity::Comfortable => 13.0,
            };
            draw_grip_dots(painter, ox + lead_pad, oy + h * 0.5, &t.text_3);
            let badge_x = ox + lead_pad + 8.0;
            let badge_r = Rect::new(badge_x, oy + (h - 18.0) * 0.5, 18.0, 18.0);
            painter.fill_rounded_rect(badge_r, 9.0, &t.subtle);
            draw_velt_four_bars(painter, badge_r.x + 4.5, badge_r.y + 9.0, &t.text_1);

            let sep_pad_y = (h * 0.21).clamp(7.0, 10.0);
            let draw_sep = |sx: f32| {
                painter.draw_line(
                    sx + sep_w * 0.45,
                    oy + sep_pad_y,
                    sx + sep_w * 0.45,
                    oy + h - sep_pad_y,
                    1.0,
                    &t.border_strong,
                );
            };
            painter.draw_line(
                badge_r.x + badge_r.w + 2.5,
                oy + sep_pad_y,
                badge_r.x + badge_r.w + 2.5,
                oy + h - sep_pad_y,
                1.0,
                &t.border_strong,
            );
            let mut x = badge_r.x + badge_r.w + 6.0;
            let mut first = true;
            let val_font = match cfg.density {
                WidgetDensity::Compact => FontStyle::SmallMono,
                WidgetDensity::Standard | WidgetDensity::Comfortable => FontStyle::Mono,
            };
            let top_y = oy + ((h - 28.0) * 0.5).max(4.0);
            let bar_y = oy + h
                - match cfg.density {
                    WidgetDensity::Compact => 8.0,
                    WidgetDensity::Standard => 10.0,
                    WidgetDensity::Comfortable => 11.0,
                };

            for &metric in cfg.metric_order.as_slice() {
                if !pill_metric_enabled(
                    cfg,
                    metric,
                    metrics.gpu_pct.is_some(),
                    metrics.disk_pct.is_some(),
                ) {
                    continue;
                }
                if !first {
                    draw_sep(x);
                    x += sep_w;
                }
                let bw = pill_compact_metric_w(metric, cfg.density, cfg.show_labels);
                match metric {
                    WidgetMetric::Cpu => {
                        let pct = fmt_pill_pct(text_buf, "", metrics.cpu_pct.map(|_| cpu), false);
                        if cfg.show_labels {
                            painter.draw_text(
                                "CPU",
                                Rect::new(x, top_y, 26.0, 16.0),
                                FontStyle::Small,
                                TextAlign::Left,
                                &t.text_3,
                            );
                            painter.draw_text(
                                pct,
                                Rect::new(x + 26.0, top_y - 1.0, bw - 26.0, 17.0),
                                val_font,
                                TextAlign::Right,
                                &t.text_1,
                            );
                        } else {
                            let pct_y = if cfg.show_bars { top_y - 1.0 } else { oy };
                            let pct_h = if cfg.show_bars { 17.0 } else { h };
                            painter.draw_text(
                                pct,
                                Rect::new(x, pct_y, bw, pct_h),
                                val_font,
                                TextAlign::Center,
                                &t.text_1,
                            );
                        }
                        if cfg.show_bars {
                            crate::components::widgets::draw_progress_bar(
                                painter,
                                &t,
                                Rect::new(x, bar_y, bw, 3.0),
                                disp_cpu,
                                cpu_col,
                                1.5,
                                0.0,
                            );
                        }
                    }
                    WidgetMetric::Memory => {
                        let pct = fmt_pill_pct(text_buf, "", mem, false);
                        if cfg.show_labels {
                            painter.draw_text(
                                "MEM",
                                Rect::new(x, top_y, 28.0, 16.0),
                                FontStyle::Small,
                                TextAlign::Left,
                                &t.text_3,
                            );
                            painter.draw_text(
                                pct,
                                Rect::new(x + 28.0, top_y - 1.0, bw - 28.0, 17.0),
                                val_font,
                                TextAlign::Right,
                                &t.text_1,
                            );
                        } else {
                            let pct_y = if cfg.show_bars { top_y - 1.0 } else { oy };
                            let pct_h = if cfg.show_bars { 17.0 } else { h };
                            painter.draw_text(
                                pct,
                                Rect::new(x, pct_y, bw, pct_h),
                                val_font,
                                TextAlign::Center,
                                &t.text_1,
                            );
                        }
                        if cfg.show_bars {
                            crate::components::widgets::draw_progress_bar(
                                painter,
                                &t,
                                Rect::new(x, bar_y, bw, 3.0),
                                disp_mem,
                                mem_col,
                                1.5,
                                0.0,
                            );
                        }
                    }
                    WidgetMetric::Network => {
                        let row_h = ((h - 10.0) * 0.5).clamp(13.0, 17.0);
                        let ny = oy + (h - row_h * 2.0) * 0.5;
                        let line1 = crate::format_text(
                            text_buf,
                            format_args!(
                                "{net_first_arrow} {}",
                                PillRate(net_first_bps, cfg.byte_unit)
                            ),
                        );
                        painter.draw_text(
                            line1,
                            Rect::new(x, ny, bw, row_h),
                            FontStyle::SmallMono,
                            TextAlign::Left,
                            &t.text_2,
                        );
                        let line2 = crate::format_text(
                            text_buf,
                            format_args!(
                                "{net_second_arrow} {}",
                                PillRate(net_second_bps, cfg.byte_unit)
                            ),
                        );
                        painter.draw_text(
                            line2,
                            Rect::new(x, ny + row_h, bw, row_h),
                            FontStyle::SmallMono,
                            TextAlign::Left,
                            &t.text_3,
                        );
                    }
                    WidgetMetric::Gpu => {
                        if let Some(g) = metrics.gpu_pct {
                            let pct = fmt_pill_pct(
                                text_buf,
                                "",
                                g.round().clamp(0.0, 100.0) as u8,
                                false,
                            );
                            if cfg.show_labels {
                                let row_h = ((h - 10.0) * 0.5).clamp(13.0, 16.0);
                                let sy = oy + (h - row_h * 2.0) * 0.5;
                                painter.draw_text(
                                    "GPU",
                                    Rect::new(x, sy, bw, row_h),
                                    FontStyle::Small,
                                    TextAlign::Left,
                                    &t.text_3,
                                );
                                painter.draw_text(
                                    pct,
                                    Rect::new(x, sy + row_h, bw, row_h),
                                    val_font,
                                    TextAlign::Left,
                                    &gpu_col,
                                );
                            } else {
                                painter.draw_text(
                                    pct,
                                    Rect::new(x, oy, bw, h),
                                    val_font,
                                    TextAlign::Center,
                                    &gpu_col,
                                );
                            }
                        }
                    }
                    WidgetMetric::Npu => {
                        let pct = npu_label(text_buf, metrics.npu_pct, false);
                        if cfg.show_labels {
                            let row_h = ((h - 10.0) * 0.5).clamp(13.0, 16.0);
                            let sy = oy + (h - row_h * 2.0) * 0.5;
                            painter.draw_text(
                                "NPU",
                                Rect::new(x, sy, bw, row_h),
                                FontStyle::Small,
                                TextAlign::Left,
                                &t.text_3,
                            );
                            painter.draw_text(
                                pct,
                                Rect::new(x, sy + row_h, bw, row_h),
                                val_font,
                                TextAlign::Left,
                                &npu_col,
                            );
                        } else {
                            painter.draw_text(
                                pct,
                                Rect::new(x, oy, bw, h),
                                val_font,
                                TextAlign::Center,
                                &npu_col,
                            );
                        }
                    }
                    WidgetMetric::Disk => {
                        if let Some(d) = metrics.disk_pct {
                            let pct = fmt_pill_pct(
                                text_buf,
                                "",
                                d.round().clamp(0.0, 100.0) as u8,
                                false,
                            );
                            if cfg.show_labels {
                                let row_h = ((h - 10.0) * 0.5).clamp(13.0, 16.0);
                                let sy = oy + (h - row_h * 2.0) * 0.5;
                                painter.draw_text(
                                    "DSK",
                                    Rect::new(x, sy, bw, row_h),
                                    FontStyle::Small,
                                    TextAlign::Left,
                                    &t.text_3,
                                );
                                painter.draw_text(
                                    pct,
                                    Rect::new(x, sy + row_h, bw, row_h),
                                    val_font,
                                    TextAlign::Left,
                                    &disk_col,
                                );
                            } else {
                                painter.draw_text(
                                    pct,
                                    Rect::new(x, oy, bw, h),
                                    val_font,
                                    TextAlign::Center,
                                    &disk_col,
                                );
                            }
                        }
                    }
                    WidgetMetric::Temperature => {
                        let txt = fmt_pill_temp(text_buf, "", metrics.temp_celsius, "°");
                        painter.draw_text(
                            txt,
                            Rect::new(x, oy, bw, h),
                            FontStyle::SmallMono,
                            if cfg.show_labels {
                                TextAlign::Left
                            } else {
                                TextAlign::Center
                            },
                            &t.text_2,
                        );
                    }
                }
                x += bw;
                first = false;
            }
            let btn_sz = match cfg.density {
                WidgetDensity::Compact => 20.0,
                WidgetDensity::Standard => 22.0,
                WidgetDensity::Comfortable => 24.0,
            };
            let btn_r = Rect::new(
                ox + w - btn_sz - 6.0,
                oy + (h - btn_sz) * 0.5,
                btn_sz,
                btn_sz,
            );
            if let Some(slot) = clean_btn_out {
                *slot = Some(btn_r);
            }
            let btn_hover = hover.is_some_and(|(hx, hy)| btn_r.contains(hx, hy));
            painter.fill_rounded_rect(
                btn_r,
                btn_sz * 0.5,
                &if btn_hover { t.accent } else { t.subtle },
            );
            painter.stroke_rounded_rect(btn_r, btn_sz * 0.5, 1.0, &t.border);
            draw_clean_sparkle(
                painter,
                btn_r.x + btn_r.w * 0.5,
                btn_r.y + btn_r.h * 0.5,
                &if btn_hover { t.accent_inv } else { t.text_2 },
            );
        }
        PillStyle::Card => {
            draw_grip_dots(painter, ox + 12.0, oy + 18.0, &t.text_3);
            let badge_r = Rect::new(ox + 22.0, oy + 9.0, 18.0, 18.0);
            painter.fill_rounded_rect(badge_r, 6.0, &t.subtle);
            draw_velt_four_bars(painter, badge_r.x + 4.5, badge_r.y + 9.0, &t.text_1);
            painter.draw_text(
                "Velt",
                Rect::new(ox + 45.0, oy + 9.0, 38.0, 18.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            if cfg.metrics.has(METRIC_TEMP) || metrics.temp_celsius.is_some() {
                let txt = fmt_pill_temp(text_buf, "· ", metrics.temp_celsius, "°C");
                painter.draw_text(
                    txt,
                    Rect::new(ox + 82.0, oy + 10.0, 56.0, 16.0),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &t.text_3,
                );
            }
            let btn_r = Rect::new(ox + w - 76.0, oy + 8.0, 66.0, 22.0);
            if let Some(slot) = clean_btn_out {
                *slot = Some(btn_r);
            }
            let btn_hover = hover.is_some_and(|(hx, hy)| btn_r.contains(hx, hy));
            painter.fill_rounded_rect(btn_r, 6.0, &if btn_hover { t.accent } else { t.surface });
            if !btn_hover {
                painter.stroke_rounded_rect(btn_r, 6.0, 1.0, &t.border_strong);
            }
            painter.draw_text(
                velt_core::i18n::strings().ui_pill.clean_memory_btn,
                btn_r,
                FontStyle::Small,
                TextAlign::Center,
                &if btn_hover { t.accent_inv } else { t.text_1 },
            );

            let cspec = card_layout_spec(cfg.density);
            let pod_y = oy + cspec.pod_y;
            let pod_h = cspec.pod_h;
            let pod_w = (w - 28.0) * 0.5;
            let left_pod = Rect::new(ox + 10.0, pod_y, pod_w, pod_h);
            let right_pod = Rect::new(ox + 18.0 + pod_w, pod_y, pod_w, pod_h);
            let mem_first = cfg.metric_order.index_of(WidgetMetric::Memory)
                < cfg.metric_order.index_of(WidgetMetric::Cpu);
            let (cpu_pod, mem_pod) = if mem_first {
                (right_pod, left_pod)
            } else {
                (left_pod, right_pod)
            };
            for pod in [left_pod, right_pod] {
                painter.fill_rounded_rect(pod, 9.0, &t.subtle);
                painter.stroke_rounded_rect(pod, 9.0, 1.0, &t.border);
            }
            if cfg.show_labels {
                painter.draw_text(
                    "CPU",
                    Rect::new(cpu_pod.x + 10.0, cpu_pod.y + 6.0, 40.0, 15.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
            }
            let cpu_txt = fmt_pill_pct(text_buf, "", metrics.cpu_pct.map(|_| cpu), false);
            painter.draw_text(
                cpu_txt,
                Rect::new(
                    if cfg.show_labels {
                        cpu_pod.x + cpu_pod.w - 58.0
                    } else {
                        cpu_pod.x + 10.0
                    },
                    cpu_pod.y + 4.0,
                    48.0,
                    22.0,
                ),
                FontStyle::BodyMedium,
                if cfg.show_labels {
                    TextAlign::Right
                } else {
                    TextAlign::Left
                },
                &t.text_1,
            );
            if cfg.show_bars {
                let spark_y = cpu_pod.y + (pod_h - 24.0).max(24.0);
                let spark_h = (pod_h - (spark_y - cpu_pod.y) - 6.0).max(14.0);
                let spark_r = Rect::new(cpu_pod.x + 10.0, spark_y, cpu_pod.w - 20.0, spark_h);
                painter.draw_sparkline(spark_r, &metrics.cpu_spark, 100.0, 1.6, cpu_col);
            }

            if cfg.show_labels {
                painter.draw_text(
                    velt_core::i18n::strings().ui_pill.mem_short,
                    Rect::new(mem_pod.x + 10.0, mem_pod.y + 6.0, 44.0, 15.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
            }
            let mem_txt = fmt_pill_pct(text_buf, "", mem, false);
            let mem_val_y = if cfg.show_labels {
                mem_pod.y + 19.0
            } else {
                mem_pod.y + 9.0
            };
            painter.draw_text(
                mem_txt,
                Rect::new(mem_pod.x + 10.0, mem_val_y, 56.0, 20.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            text_buf.clear();
            crate::write_mem_unit(text_buf, metrics.mem_used_bytes, cfg.byte_unit);
            painter.draw_text(
                text_buf,
                Rect::new(mem_pod.x + 10.0, mem_pod.y + pod_h - 17.0, 74.0, 14.0),
                FontStyle::SmallMono,
                TextAlign::Left,
                &t.text_3,
            );
            painter.draw_ring_progress(
                mem_pod.x + mem_pod.w - 22.0,
                mem_pod.y + pod_h * 0.52,
                (pod_h * 0.22).clamp(11.0, 13.0),
                2.8,
                disp_mem,
                t.track,
                mem_col,
            );

            let foot_y = oy + cspec.foot_y;
            let foot_text_y = oy + cspec.foot_text_y;
            painter.draw_line(ox + 10.0, foot_y, ox + w - 10.0, foot_y, 1.0, &t.border);
            if cfg.metrics.has(METRIC_NET) {
                let net = crate::format_text(
                    text_buf,
                    format_args!(
                        "{net_first_arrow} {}  {net_second_arrow} {}",
                        PillRate(net_first_bps, cfg.byte_unit),
                        PillRate(net_second_bps, cfg.byte_unit)
                    ),
                );
                painter.draw_text(
                    net,
                    Rect::new(ox + 10.0, foot_text_y, 178.0, cspec.foot_text_h),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &t.text_2,
                );
            }
            if cfg.metrics.has(METRIC_GPU)
                && let Some(g) = metrics.gpu_pct
            {
                let gpu = g.round().clamp(0.0, 100.0) as u8;
                let lbl = fmt_pill_pct(
                    text_buf,
                    if cfg.show_labels { "GPU " } else { "" },
                    gpu,
                    false,
                );
                painter.draw_text(
                    lbl,
                    Rect::new(ox + w - 82.0, foot_text_y, 72.0, cspec.foot_text_h),
                    FontStyle::SmallMono,
                    TextAlign::Right,
                    &t.text_1,
                );
            }
        }
        PillStyle::Micro => {
            draw_grip_dots(painter, ox + 9.0, oy + h * 0.5, &t.text_3);
            let mut x = ox + 19.0;
            let mut first = true;
            let draw_sep = |sx: f32| {
                painter.draw_line(
                    sx + sep_w * 0.45,
                    oy + 6.0,
                    sx + sep_w * 0.45,
                    oy + h - 6.0,
                    1.0,
                    &t.border,
                );
            };
            for &metric in cfg.metric_order.as_slice() {
                if !pill_metric_enabled(
                    cfg,
                    metric,
                    metrics.gpu_pct.is_some(),
                    metrics.disk_pct.is_some(),
                ) {
                    continue;
                }
                if !first {
                    draw_sep(x);
                    x += sep_w;
                }
                let mw = pill_micro_metric_w(metric, cfg.density, cfg.show_labels);
                match metric {
                    WidgetMetric::Cpu => {
                        let lbl = fmt_pill_pct(
                            text_buf,
                            if cfg.show_labels { "C " } else { "" },
                            metrics.cpu_pct.map(|_| cpu),
                            cfg.show_labels,
                        );
                        painter.draw_text(
                            lbl,
                            Rect::new(x, oy, mw, h - 2.0),
                            FontStyle::SmallMono,
                            if cfg.show_labels {
                                TextAlign::Left
                            } else {
                                TextAlign::Center
                            },
                            &t.text_1,
                        );
                    }
                    WidgetMetric::Memory => {
                        let lbl = fmt_pill_pct(
                            text_buf,
                            if cfg.show_labels { "M " } else { "" },
                            mem,
                            cfg.show_labels,
                        );
                        painter.draw_text(
                            lbl,
                            Rect::new(x, oy, mw, h - 2.0),
                            FontStyle::SmallMono,
                            if cfg.show_labels {
                                TextAlign::Left
                            } else {
                                TextAlign::Center
                            },
                            &t.text_1,
                        );
                    }
                    WidgetMetric::Network => {
                        let net = crate::format_text(
                            text_buf,
                            format_args!(
                                "{net_first_arrow}{} {net_second_arrow}{}",
                                PillRate(net_first_bps, cfg.byte_unit),
                                PillRate(net_second_bps, cfg.byte_unit)
                            ),
                        );
                        painter.draw_text(
                            net,
                            Rect::new(x, oy, mw, h - 2.0),
                            FontStyle::SmallMono,
                            TextAlign::Left,
                            &t.text_2,
                        );
                    }
                    WidgetMetric::Gpu => {
                        if let Some(g) = metrics.gpu_pct {
                            let lbl = fmt_pill_pct(
                                text_buf,
                                if cfg.show_labels { "G " } else { "" },
                                g.round().clamp(0.0, 100.0) as u8,
                                cfg.show_labels,
                            );
                            painter.draw_text(
                                lbl,
                                Rect::new(x, oy, mw, h - 2.0),
                                FontStyle::SmallMono,
                                if cfg.show_labels {
                                    TextAlign::Left
                                } else {
                                    TextAlign::Center
                                },
                                &t.text_2,
                            );
                        }
                    }
                    WidgetMetric::Npu => {
                        let lbl = npu_label(text_buf, metrics.npu_pct, cfg.show_labels);
                        painter.draw_text(
                            lbl,
                            Rect::new(x, oy, mw, h - 2.0),
                            FontStyle::SmallMono,
                            if cfg.show_labels {
                                TextAlign::Left
                            } else {
                                TextAlign::Center
                            },
                            &t.text_2,
                        );
                    }
                    WidgetMetric::Disk => {
                        if let Some(d) = metrics.disk_pct {
                            let lbl = fmt_pill_pct(
                                text_buf,
                                if cfg.show_labels { "D " } else { "" },
                                d.round().clamp(0.0, 100.0) as u8,
                                cfg.show_labels,
                            );
                            painter.draw_text(
                                lbl,
                                Rect::new(x, oy, mw, h - 2.0),
                                FontStyle::SmallMono,
                                if cfg.show_labels {
                                    TextAlign::Left
                                } else {
                                    TextAlign::Center
                                },
                                &t.text_2,
                            );
                        }
                    }
                    WidgetMetric::Temperature => {
                        let txt = fmt_pill_temp(text_buf, "", metrics.temp_celsius, "°C");
                        painter.draw_text(
                            txt,
                            Rect::new(x, oy, mw, h - 2.0),
                            FontStyle::SmallMono,
                            if cfg.show_labels {
                                TextAlign::Left
                            } else {
                                TextAlign::Center
                            },
                            &t.text_2,
                        );
                    }
                }
                x += mw;
                first = false;
            }
            if cfg.show_bars {
                let bar_w = (w - 12.0).max(4.0);
                let cpu_w = metrics
                    .cpu_pct
                    .map_or(0.0, |_| (bar_w * (disp_cpu / 100.0)).max(2.0));
                let mem_w = (bar_w * (disp_mem / 100.0)).min(bar_w - cpu_w).max(0.0);
                painter.fill_rounded_rect(
                    Rect::new(ox + 6.0, oy + h - 3.0, bar_w, 2.0),
                    1.0,
                    &t.track,
                );
                painter.fill_rounded_rect(
                    Rect::new(ox + 6.0, oy + h - 3.0, cpu_w, 2.0),
                    1.0,
                    &cpu_col,
                );
                if mem_w > 1.0 {
                    painter.fill_rounded_rect(
                        Rect::new(ox + 6.0 + cpu_w, oy + h - 3.0, mem_w, 2.0),
                        1.0,
                        &t.text_2,
                    );
                }
            }
        }
        PillStyle::Ring => {
            draw_grip_dots(painter, ox + 12.0, oy + 17.0, &t.text_3);
            painter.draw_text(
                velt_core::i18n::strings().ui_pill.brand_gauge,
                Rect::new(ox + 21.0, oy + 8.0, 88.0, 18.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_1,
            );
            let t_txt = fmt_pill_temp(text_buf, "", metrics.temp_celsius, "°C");
            painter.draw_text(
                t_txt,
                Rect::new(ox + w - 64.0, oy + 9.0, 34.0, 16.0),
                FontStyle::SmallMono,
                TextAlign::Right,
                &t.text_3,
            );
            let btn_r = Rect::new(ox + w - 26.0, oy + 8.0, 18.0, 18.0);
            if let Some(slot) = clean_btn_out {
                *slot = Some(btn_r);
            }
            let btn_hover = hover.is_some_and(|(hx, hy)| btn_r.contains(hx, hy));
            painter.fill_rounded_rect(btn_r, 5.0, &if btn_hover { t.accent } else { t.subtle });
            painter.stroke_rounded_rect(btn_r, 5.0, 1.0, &t.border);
            draw_clean_sparkle(
                painter,
                btn_r.x + btn_r.w * 0.5,
                btn_r.y + btn_r.h * 0.5,
                &if btn_hover { t.accent_inv } else { t.text_2 },
            );

            let mem_first = cfg.metric_order.index_of(WidgetMetric::Memory)
                < cfg.metric_order.index_of(WidgetMetric::Cpu);
            let (cpu_cx, mem_cx) = if mem_first {
                (ox + w * 0.72, ox + w * 0.28)
            } else {
                (ox + w * 0.28, ox + w * 0.72)
            };
            let cy = oy + 66.0;
            let val_y = if cfg.show_labels { cy - 12.0 } else { cy - 9.0 };
            painter.draw_arc_gauge(cpu_cx, cy, 24.0, 3.2, disp_cpu, t.track, cpu_col);
            let cpu_txt = fmt_pill_pct(text_buf, "", metrics.cpu_pct.map(|_| cpu), false);
            painter.draw_text(
                cpu_txt,
                Rect::new(cpu_cx - 24.0, val_y, 48.0, 18.0),
                FontStyle::BodyMedium,
                TextAlign::Center,
                &t.text_1,
            );
            if cfg.show_labels {
                painter.draw_text(
                    "CPU",
                    Rect::new(cpu_cx - 20.0, cy + 5.0, 40.0, 14.0),
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_3,
                );
            }
            if cfg.metrics.has(METRIC_GPU)
                && let Some(g) = metrics.gpu_pct
            {
                let g_txt = fmt_pill_pct(
                    text_buf,
                    if cfg.show_labels { "GPU " } else { "" },
                    g.round().clamp(0.0, 100.0) as u8,
                    false,
                );
                painter.draw_text(
                    g_txt,
                    Rect::new(cpu_cx - 34.0, oy + 96.0, 68.0, 15.0),
                    FontStyle::SmallMono,
                    TextAlign::Center,
                    &t.text_3,
                );
            }

            painter.draw_arc_gauge(mem_cx, cy, 24.0, 3.2, disp_mem, t.track, mem_col);
            let mem_txt = fmt_pill_pct(text_buf, "", mem, false);
            painter.draw_text(
                mem_txt,
                Rect::new(mem_cx - 24.0, val_y, 48.0, 18.0),
                FontStyle::BodyMedium,
                TextAlign::Center,
                &t.text_1,
            );
            if cfg.show_labels {
                painter.draw_text(
                    velt_core::i18n::strings().ui_pill.mem_short,
                    Rect::new(mem_cx - 20.0, cy + 5.0, 40.0, 14.0),
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_3,
                );
            }
            text_buf.clear();
            crate::write_mem_unit(text_buf, metrics.mem_used_bytes, cfg.byte_unit);
            painter.draw_text(
                text_buf,
                Rect::new(mem_cx - 38.0, oy + 96.0, 76.0, 15.0),
                FontStyle::SmallMono,
                TextAlign::Center,
                &t.text_3,
            );

            let foot_y = oy + h - 28.0;
            painter.draw_line(ox + 10.0, foot_y, ox + w - 10.0, foot_y, 1.0, &t.border);
            if cfg.metrics.has(METRIC_NET) {
                let net = crate::format_text(
                    text_buf,
                    format_args!(
                        "{net_first_arrow}{} · {net_second_arrow}{}",
                        PillRate(net_first_bps, cfg.byte_unit),
                        PillRate(net_second_bps, cfg.byte_unit)
                    ),
                );
                painter.draw_text(
                    net,
                    Rect::new(ox + 10.0, foot_y + 5.0, w - 20.0, 18.0),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &t.text_2,
                );
            }
        }
    }
}

const PILL_EMA_TAU_SECS: f32 = 0.18;

pub(crate) fn pill_ema_alpha(dt_secs: f32) -> f32 {
    let dt = if dt_secs.is_finite() {
        dt_secs.clamp(0.0, 1.0)
    } else {
        0.0
    };
    1.0 - (-dt / PILL_EMA_TAU_SECS).exp()
}

pub struct FloatingPillView {
    painter: Painter,
    pub theme: Theme,
    pub width: f32,
    pub height: f32,
    pub hover: Option<(f32, f32)>,
    clean_btn_rect: Option<Rect>,
    anim_cpu: f32,
    anim_mem: f32,
    anim_init: bool,
    last_smooth_at: Option<std::time::Instant>,
    pulse_phase: f32,
    text_buf: String,
    dpi: u32,
}

impl FloatingPillView {
    pub fn new(dpi: u32, theme: Theme) -> windows_core::Result<Self> {
        Ok(Self {
            painter: Painter::new(dpi, 100)?,
            theme,
            width: 296.0,
            height: PILL_COMPACT_H,
            hover: None,
            clean_btn_rect: None,
            anim_cpu: 0.0,
            anim_mem: 0.0,
            anim_init: false,
            last_smooth_at: None,
            pulse_phase: 0.0,
            text_buf: String::with_capacity(96),
            dpi: dpi.max(96),
        })
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        let dpi = dpi.max(96);
        if self.dpi == dpi {
            return;
        }
        self.dpi = dpi;
        self.painter.set_dpi(dpi);
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.painter.resize(width, height);
    }

    pub fn set_render_preference(&mut self, pref: RenderPreference) {
        self.painter.set_render_preference(pref);
    }

    pub fn discard_resources(&mut self) {
        self.painter.discard_resources();
    }

    pub fn hit_test_clean_btn(&self, lx: f32, ly: f32) -> bool {
        self.clean_btn_rect.is_some_and(|r| r.contains(lx, ly))
    }

    fn smooth_metrics(&mut self, current_cpu: Option<f32>, mem_pct: f32) -> (f32, f32, u8, u8) {
        self.smooth_metrics_at(std::time::Instant::now(), current_cpu, mem_pct)
    }

    fn smooth_metrics_at(
        &mut self,
        now: std::time::Instant,
        current_cpu: Option<f32>,
        mem_pct: f32,
    ) -> (f32, f32, u8, u8) {
        let cpu_pct = current_cpu.unwrap_or_default();
        if !self.anim_init || current_cpu.is_none() {
            self.anim_cpu = cpu_pct;
            self.anim_mem = mem_pct;
            self.anim_init = current_cpu.is_some();
            self.last_smooth_at = Some(now);
        } else {
            let dt = self.last_smooth_at.map_or(0.0, |last| {
                now.saturating_duration_since(last).as_secs_f32()
            });
            self.last_smooth_at = Some(now);
            let alpha = pill_ema_alpha(dt);
            self.anim_cpu += (cpu_pct - self.anim_cpu) * alpha;
            self.anim_mem += (mem_pct - self.anim_mem) * alpha;
        }
        let disp_cpu = self.anim_cpu.clamp(0.0, 100.0);
        let disp_mem = self.anim_mem.clamp(0.0, 100.0);
        let cpu = disp_cpu.round().clamp(0.0, 100.0) as u8;
        let mem = disp_mem.round().clamp(0.0, 100.0) as u8;
        (disp_cpu, disp_mem, cpu, mem)
    }

    pub fn paint(&mut self, hwnd: HWND, cfg: &PillDisplayConfig, metrics: PillMetrics) {
        self.painter.set_language(velt_core::i18n::current_lang());
        let (disp_cpu, disp_mem, cpu, mem) = self.smooth_metrics(metrics.cpu_pct, metrics.mem_pct);
        self.pulse_phase = (self.pulse_phase + 0.22) % std::f32::consts::TAU;
        let t = resolve_pill_theme(&self.theme, cfg.surface);
        if self.painter.begin(hwnd, t.panel).is_err() {
            return;
        }
        let ideal = pill_dimensions(cfg, metrics.gpu_pct.is_some(), metrics.disk_pct.is_some());
        let (w, h) = self.painter.viewport_dip();
        self.width = w;
        self.height = h;
        self.clean_btn_rect = None;

        if w + 0.5 < ideal.0 || h + 0.5 < ideal.1 {
            self.paint_constrained(
                cfg.metrics,
                cfg.metric_order,
                cfg.net_speed_order,
                cfg.show_labels,
                cfg.byte_unit,
                false,
                true,
                metrics,
                cpu,
                mem,
                t.text_1,
            );
            self.painter.end();
            return;
        }

        draw_floating_pill_widget(
            &self.painter,
            &self.theme,
            Rect::new(0.0, 0.0, w, h),
            cfg,
            metrics,
            disp_cpu,
            disp_mem,
            &mut self.text_buf,
            self.hover,
            Some(&mut self.clean_btn_rect),
        );
        self.painter.end();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_taskbar_bar_metric(
    painter: &Painter,
    t: &Theme,
    x: f32,
    oy: f32,
    h: f32,
    spec: TaskbarMetricsSpec,
    show_labels: bool,
    label: &str,
    val: Option<u8>,
    disp_val: f32,
    metric_kind: MetricKind,
    text_buf: &mut String,
) {
    let val_col =
        crate::components::widgets::threshold_metric_color_for(t, metric_kind, disp_val, t.text_1);
    let bar_col = crate::components::widgets::threshold_metric_color_for(
        t,
        metric_kind,
        disp_val,
        t.metric_color(metric_kind),
    );
    let text_h = spec.line_h.min((h - 10.0).max(12.0));
    let top_y = oy + ((h - text_h - 8.0) * 0.5).max(1.0);
    let pct = fmt_pill_pct(text_buf, "", val, false);
    if show_labels {
        painter.draw_text(
            label,
            Rect::new(x, top_y, spec.label_w, text_h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        painter.draw_text(
            pct,
            Rect::new(
                x + spec.label_w,
                top_y - 1.0,
                spec.bar_w - spec.label_w,
                text_h,
            ),
            FontStyle::Mono,
            TextAlign::Right,
            &val_col,
        );
    } else {
        painter.draw_text(
            pct,
            Rect::new(x, top_y - 1.0, spec.bar_w, text_h),
            FontStyle::Mono,
            TextAlign::Center,
            &val_col,
        );
    }
    crate::components::widgets::draw_progress_bar(
        painter,
        t,
        Rect::new(x, oy + h - 9.0, spec.bar_w, 3.0),
        disp_val,
        bar_col,
        1.5,
        0.0,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_taskbar_stack_metric(
    painter: &Painter,
    t: &Theme,
    x: f32,
    oy: f32,
    h: f32,
    spec: TaskbarMetricsSpec,
    show_labels: bool,
    label: &str,
    raw_pct: f32,
    metric_kind: MetricKind,
    text_buf: &mut String,
) {
    let clamped = raw_pct.clamp(0.0, 100.0);
    let val = clamped.round() as u8;
    let col = crate::components::widgets::threshold_metric_color_for(
        t,
        metric_kind,
        clamped,
        t.metric_color(metric_kind),
    );
    let pct = fmt_pill_pct(text_buf, "", val, false);
    if show_labels {
        let row_h = ((h - 4.0) * 0.5).max(12.0);
        let sy = oy + (h - row_h * 2.0) * 0.5;
        painter.draw_text(
            label,
            Rect::new(x, sy, spec.stack_w, row_h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        painter.draw_text(
            pct,
            Rect::new(x, sy + row_h, spec.stack_w, row_h),
            FontStyle::Mono,
            TextAlign::Left,
            &col,
        );
    } else {
        painter.draw_text(
            pct,
            Rect::new(x, oy, spec.stack_w, h),
            FontStyle::Mono,
            TextAlign::Center,
            &col,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_taskbar_net_block(
    painter: &Painter,
    t: &Theme,
    x: f32,
    oy: f32,
    h: f32,
    col_w: f32,
    order: NetSpeedOrder,
    rx_bps: Option<u64>,
    tx_bps: Option<u64>,
    byte_unit: velt_core::ByteUnit,
    text_buf: &mut String,
) {
    let row_h = ((h - 8.0) * 0.5).max(12.0);
    let top_y = oy + (h - row_h * 2.0) * 0.5;
    let ((first_arrow, first_bps), (second_arrow, second_bps)) =
        net_pair_order(order, rx_bps, tx_bps);
    let line1 = crate::format_text(
        text_buf,
        format_args!("{first_arrow} {}", PillRate(first_bps, byte_unit)),
    );
    painter.draw_text(
        line1,
        Rect::new(x, top_y, col_w, row_h),
        FontStyle::SmallMono,
        TextAlign::Left,
        &t.text_2,
    );
    let line2 = crate::format_text(
        text_buf,
        format_args!("{second_arrow} {}", PillRate(second_bps, byte_unit)),
    );
    painter.draw_text(
        line2,
        Rect::new(x, top_y + row_h, col_w, row_h),
        FontStyle::SmallMono,
        TextAlign::Left,
        &t.text_3,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_taskbar_dual_scalar(
    painter: &Painter,
    t: &Theme,
    rect: Rect,
    spec: TaskbarMetricsSpec,
    show_labels: bool,
    bit: u8,
    cpu: u8,
    mem: u8,
    metrics: PillMetrics,
    text_buf: &mut String,
) {
    let Some((label, val, pct)) =
        scalar_metric_value(bit, cpu, mem, metrics.gpu_pct, metrics.disk_pct)
    else {
        return;
    };
    let col = threshold_color_for_bit(t, bit, pct, t.text_1);
    let txt = fmt_pill_pct(
        text_buf,
        "",
        (bit != METRIC_CPU || metrics.cpu_pct.is_some()).then_some(val),
        false,
    );
    if show_labels {
        painter.draw_text(
            label,
            Rect::new(rect.x, rect.y, spec.label_w, rect.h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        painter.draw_text(
            txt,
            Rect::new(rect.x + spec.label_w, rect.y, rect.w - spec.label_w, rect.h),
            FontStyle::SmallMono,
            TextAlign::Right,
            &col,
        );
    } else {
        painter.draw_text(txt, rect, FontStyle::SmallMono, TextAlign::Center, &col);
    }
}

fn draw_taskbar_tray_badge(painter: &Painter, t: &Theme, x: f32, oy: f32, h: f32) {
    let badge = Rect::new(
        x,
        oy + (h - TASKBAR_TRAY_BADGE_W) * 0.5,
        TASKBAR_TRAY_BADGE_W,
        TASKBAR_TRAY_BADGE_W,
    );
    painter.fill_rounded_rect(badge, TASKBAR_TRAY_BADGE_W * 0.5, &t.subtle);
    painter.stroke_rounded_rect(badge, TASKBAR_TRAY_BADGE_W * 0.5, 1.0, &t.border);
    draw_clean_sparkle(
        painter,
        badge.x + badge.w * 0.5,
        badge.y + badge.h * 0.5,
        &t.text_2,
    );
}

/// Renders the taskbar capsule into `rect` without heap allocation.
/// Shared by both the real taskbar window and offscreen visual audit tests.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub fn draw_taskbar_capsule_widget(
    painter: &Painter,
    base_theme: &Theme,
    rect: Rect,
    cfg: &TaskbarDisplayConfig,
    metrics: PillMetrics,
    disp_cpu: f32,
    disp_mem: f32,
    text_buf: &mut String,
    hovered: bool,
) {
    let mode = if cfg.dark_taskbar {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    let t = Theme::with_custom_accent(mode, base_theme.accent_color, base_theme.custom_accent_hex);
    let cpu = disp_cpu.round().clamp(0.0, 100.0) as u8;
    let mem = disp_mem.round().clamp(0.0, 100.0) as u8;
    let ox = rect.x;
    let oy = rect.y;
    let w = rect.w;
    let h = rect.h;

    let hover_bg = if cfg.dark_taskbar {
        D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.06,
        }
    } else {
        D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.035,
        }
    };

    let spec = taskbar_spec(cfg.density, cfg.show_labels, cfg.font_scale_pct);
    let capsule = Rect::new(ox + 0.5, oy + 0.5, (w - 1.0).max(1.0), (h - 1.0).max(1.0));
    let radius = if cfg.vertical {
        10.0
    } else {
        (capsule.h * 0.5).min(20.0)
    };
    let mut capsule_bg = t.panel;
    capsule_bg.a *= cfg.opacity_pct.clamp(40, 100) as f32 / 100.0;
    painter.fill_rounded_rect(capsule, radius, &capsule_bg);
    if hovered {
        painter.fill_rounded_rect(capsule, radius, &hover_bg);
    }
    painter.stroke_rounded_rect(capsule, radius, 1.0, &t.border_strong);

    if cfg.vertical {
        let vspec = vertical_taskbar_spec_scaled(cfg.density, cfg.font_scale_pct);
        let mut y = oy + vspec.pad_y;
        let mut drawn = 0usize;
        let ((first_arrow, first_bps), (second_arrow, second_bps)) =
            net_pair_order(cfg.net_speed_order, metrics.rx_bps, metrics.tx_bps);
        for &metric in cfg.metric_order.as_slice() {
            let bit = metric.bit();
            if !cfg.metrics.has(bit) {
                continue;
            }
            if !matches!(
                metric,
                WidgetMetric::Cpu
                    | WidgetMetric::Memory
                    | WidgetMetric::Network
                    | WidgetMetric::Gpu
                    | WidgetMetric::Disk
            ) {
                continue;
            }
            if bit == METRIC_GPU && metrics.gpu_pct.is_none() {
                continue;
            }
            if bit == METRIC_DISK && metrics.disk_pct.is_none() {
                continue;
            }
            if drawn > 0 {
                painter.draw_line(
                    ox + 8.0,
                    y - vspec.gap * 0.5,
                    ox + w - 8.0,
                    y - vspec.gap * 0.5,
                    1.0,
                    &t.border,
                );
            }
            if bit == METRIC_NET {
                let half_h = (vspec.net_h * 0.5).floor();
                let line1 = crate::format_text(
                    text_buf,
                    format_args!("{first_arrow}{}", PillRate(first_bps, cfg.byte_unit)),
                );
                painter.draw_text(
                    line1,
                    Rect::new(ox + 3.0, y, w - 6.0, half_h),
                    FontStyle::SmallMono,
                    TextAlign::Center,
                    &t.text_2,
                );
                let line2 = crate::format_text(
                    text_buf,
                    format_args!("{second_arrow}{}", PillRate(second_bps, cfg.byte_unit)),
                );
                painter.draw_text(
                    line2,
                    Rect::new(ox + 3.0, y + half_h, w - 6.0, vspec.net_h - half_h),
                    FontStyle::SmallMono,
                    TextAlign::Center,
                    &t.text_3,
                );
                y += vspec.net_h + vspec.gap;
            } else if let Some((label, val, pct)) =
                scalar_metric_value(bit, cpu, mem, metrics.gpu_pct, metrics.disk_pct)
            {
                let col = threshold_color_for_bit(&t, bit, pct, t.text_1);
                let txt = fmt_pill_pct(
                    text_buf,
                    "",
                    (bit != METRIC_CPU || metrics.cpu_pct.is_some()).then_some(val),
                    false,
                );
                if cfg.show_labels {
                    let lbl_h = (vspec.scalar_label_h * 0.46).floor();
                    painter.draw_text(
                        label,
                        Rect::new(ox + 3.0, y, w - 6.0, lbl_h),
                        FontStyle::Small,
                        TextAlign::Center,
                        &t.text_3,
                    );
                    painter.draw_text(
                        txt,
                        Rect::new(ox + 3.0, y + lbl_h, w - 6.0, vspec.scalar_label_h - lbl_h),
                        FontStyle::SmallMono,
                        TextAlign::Center,
                        &col,
                    );
                    y += vspec.scalar_label_h + vspec.gap;
                } else {
                    painter.draw_text(
                        txt,
                        Rect::new(ox + 3.0, y, w - 6.0, vspec.scalar_nolabel_h),
                        FontStyle::SmallMono,
                        TextAlign::Center,
                        &col,
                    );
                    y += vspec.scalar_nolabel_h + vspec.gap;
                }
            }
            drawn += 1;
        }
        if drawn == 0 {
            draw_velt_four_bars(painter, ox + (w - 10.0) * 0.5, oy + h * 0.5, &t.text_1);
        }
        return;
    }

    let draw_sep = |sx: f32| {
        painter.draw_line(
            sx + spec.sep_w * 0.45,
            oy + 8.0,
            sx + spec.sep_w * 0.45,
            oy + (h - 8.0).max(9.0),
            1.0,
            &t.border_strong,
        );
    };

    match cfg.layout_mode {
        TaskbarLayoutMode::CompactSingle => {
            let badge_r = Rect::new(
                ox + TASKBAR_PAD_LEFT,
                oy + (h - TASKBAR_BRAND_BADGE_W) * 0.5,
                TASKBAR_BRAND_BADGE_W,
                TASKBAR_BRAND_BADGE_W,
            );
            painter.fill_rounded_rect(badge_r, TASKBAR_BRAND_BADGE_W * 0.5, &t.subtle);
            draw_velt_four_bars(painter, badge_r.x + 4.2, badge_r.y + 9.0, &t.text_1);

            let (segs, count) = taskbar_compact_segments_ordered(
                cfg.metrics,
                cfg.metric_order,
                metrics.gpu_pct.is_some(),
                metrics.disk_pct.is_some(),
            );
            if count == 0 {
                painter.draw_text(
                    "Velt",
                    Rect::new(badge_r.x + badge_r.w + 6.0, oy, 32.0, h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );
                if cfg.show_tray_preview {
                    let sx = ox + 68.0;
                    draw_sep(sx);
                    draw_taskbar_tray_badge(painter, &t, sx + spec.sep_w, oy, h);
                }
                return;
            }

            painter.draw_line(
                ox + TASKBAR_PAD_LEFT + TASKBAR_BRAND_BADGE_W + 4.5,
                oy + 8.0,
                ox + TASKBAR_PAD_LEFT + TASKBAR_BRAND_BADGE_W + 4.5,
                oy + (h - 8.0).max(9.0),
                1.0,
                &t.border_strong,
            );

            let mut x = ox + TASKBAR_LEADING_W;
            for (idx, seg) in segs.into_iter().take(count).flatten().enumerate() {
                if idx > 0 {
                    draw_sep(x);
                    x += spec.sep_w;
                }
                match seg {
                    TaskbarSegmentKind::Cpu => draw_taskbar_bar_metric(
                        painter,
                        &t,
                        x,
                        oy,
                        h,
                        spec,
                        cfg.show_labels,
                        "CPU",
                        metrics.cpu_pct.map(|_| cpu),
                        disp_cpu,
                        MetricKind::Cpu,
                        text_buf,
                    ),
                    TaskbarSegmentKind::Mem => draw_taskbar_bar_metric(
                        painter,
                        &t,
                        x,
                        oy,
                        h,
                        spec,
                        cfg.show_labels,
                        "MEM",
                        Some(mem),
                        disp_mem,
                        MetricKind::Memory,
                        text_buf,
                    ),
                    TaskbarSegmentKind::Net => draw_taskbar_net_block(
                        painter,
                        &t,
                        x,
                        oy,
                        h,
                        spec.net_w,
                        cfg.net_speed_order,
                        metrics.rx_bps,
                        metrics.tx_bps,
                        cfg.byte_unit,
                        text_buf,
                    ),
                    TaskbarSegmentKind::Gpu => {
                        if let Some(g) = metrics.gpu_pct {
                            draw_taskbar_stack_metric(
                                painter,
                                &t,
                                x,
                                oy,
                                h,
                                spec,
                                cfg.show_labels,
                                "GPU",
                                g,
                                MetricKind::Gpu,
                                text_buf,
                            );
                        }
                    }
                    TaskbarSegmentKind::Disk => {
                        if let Some(d) = metrics.disk_pct {
                            draw_taskbar_stack_metric(
                                painter,
                                &t,
                                x,
                                oy,
                                h,
                                spec,
                                cfg.show_labels,
                                "DSK",
                                d,
                                MetricKind::Disk,
                                text_buf,
                            );
                        }
                    }
                }
                x += seg.width_with_spec(spec);
            }
            if cfg.show_tray_preview {
                draw_sep(x);
                draw_taskbar_tray_badge(painter, &t, x + spec.sep_w, oy, h);
            }
        }
        TaskbarLayoutMode::DualRow => {
            draw_velt_four_bars(painter, ox + 9.0, oy + h * 0.5, &t.text_1);

            let (cols, count) = taskbar_columns_ordered(
                cfg.metrics,
                cfg.metric_order,
                metrics.gpu_pct.is_some(),
                metrics.disk_pct.is_some(),
            );
            if count == 0 {
                painter.draw_text(
                    "Velt",
                    Rect::new(ox + 26.0, oy, 36.0, h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );
                if cfg.show_tray_preview {
                    let sx = ox + 68.0;
                    draw_sep(sx);
                    draw_taskbar_tray_badge(painter, &t, sx + spec.sep_w, oy, h);
                }
                return;
            }

            painter.draw_line(
                ox + 23.5,
                oy + 8.0,
                ox + 23.5,
                oy + (h - 8.0).max(9.0),
                1.0,
                &t.border_strong,
            );

            let row_h = ((h - 8.0) * 0.5).max(12.0);
            let top_y = oy + (h - row_h * 2.0) * 0.5;
            let bot_y = top_y + row_h;
            let mut x = ox + TASKBAR_DUAL_LEADING_W;
            for (idx, col) in cols.into_iter().take(count).flatten().enumerate() {
                if idx > 0 {
                    draw_sep(x);
                    x += spec.sep_w;
                }
                let cw = match col {
                    TaskbarColumn::Pair(_, _) => spec.pair_w,
                    TaskbarColumn::Net => spec.net_w,
                };
                match col {
                    TaskbarColumn::Pair(top_bit, bot_bit) => {
                        if let Some(bot) = bot_bit {
                            draw_taskbar_dual_scalar(
                                painter,
                                &t,
                                Rect::new(x, top_y, cw, row_h),
                                spec,
                                cfg.show_labels,
                                top_bit,
                                cpu,
                                mem,
                                metrics,
                                text_buf,
                            );
                            draw_taskbar_dual_scalar(
                                painter,
                                &t,
                                Rect::new(x, bot_y, cw, row_h),
                                spec,
                                cfg.show_labels,
                                bot,
                                cpu,
                                mem,
                                metrics,
                                text_buf,
                            );
                        } else {
                            let single_h = spec.line_h.min((h - 4.0).max(12.0));
                            draw_taskbar_dual_scalar(
                                painter,
                                &t,
                                Rect::new(x, oy + (h - single_h) * 0.5, cw, single_h),
                                spec,
                                cfg.show_labels,
                                top_bit,
                                cpu,
                                mem,
                                metrics,
                                text_buf,
                            );
                        }
                    }
                    TaskbarColumn::Net => draw_taskbar_net_block(
                        painter,
                        &t,
                        x,
                        oy,
                        h,
                        spec.net_w,
                        cfg.net_speed_order,
                        metrics.rx_bps,
                        metrics.tx_bps,
                        cfg.byte_unit,
                        text_buf,
                    ),
                }
                x += cw;
            }
            if cfg.show_tray_preview {
                draw_sep(x);
                draw_taskbar_tray_badge(painter, &t, x + spec.sep_w, oy, h);
            }
        }
        TaskbarLayoutMode::SplitDual => {
            let badge_r = Rect::new(
                ox + TASKBAR_PAD_LEFT,
                oy + (h - TASKBAR_BRAND_BADGE_W) * 0.5,
                TASKBAR_BRAND_BADGE_W,
                TASKBAR_BRAND_BADGE_W,
            );
            painter.fill_rounded_rect(badge_r, TASKBAR_BRAND_BADGE_W * 0.5, &t.subtle);
            draw_velt_four_bars(painter, badge_r.x + 4.2, badge_r.y + 9.0, &t.text_1);

            let (segs, count) = taskbar_compact_segments_ordered(
                cfg.metrics,
                cfg.metric_order,
                metrics.gpu_pct.is_some(),
                metrics.disk_pct.is_some(),
            );
            if count == 0 {
                painter.draw_text(
                    "Velt",
                    Rect::new(badge_r.x + badge_r.w + 6.0, oy, 32.0, h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );
                if cfg.show_tray_preview {
                    let sx = ox + 68.0;
                    draw_sep(sx);
                    draw_taskbar_tray_badge(painter, &t, sx + spec.sep_w, oy, h);
                }
                return;
            }

            painter.draw_line(
                ox + TASKBAR_PAD_LEFT + TASKBAR_BRAND_BADGE_W + 4.5,
                oy + 8.0,
                ox + TASKBAR_PAD_LEFT + TASKBAR_BRAND_BADGE_W + 4.5,
                oy + (h - 8.0).max(9.0),
                1.0,
                &t.border_strong,
            );

            let mut x = ox + TASKBAR_LEADING_W;
            let mut prev_is_net: Option<bool> = None;
            for seg in segs.into_iter().take(count).flatten() {
                let is_net = seg == TaskbarSegmentKind::Net;
                if let Some(prev) = prev_is_net {
                    if prev || is_net {
                        x += TASKBAR_SPLIT_GAP;
                    } else {
                        draw_sep(x);
                        x += spec.sep_w;
                    }
                }
                match seg {
                    TaskbarSegmentKind::Cpu => {
                        draw_taskbar_bar_metric(
                            painter,
                            &t,
                            x,
                            oy,
                            h,
                            spec,
                            cfg.show_labels,
                            "CPU",
                            metrics.cpu_pct.map(|_| cpu),
                            disp_cpu,
                            MetricKind::Cpu,
                            text_buf,
                        );
                        x += seg.width_with_spec(spec);
                    }
                    TaskbarSegmentKind::Mem => {
                        draw_taskbar_bar_metric(
                            painter,
                            &t,
                            x,
                            oy,
                            h,
                            spec,
                            cfg.show_labels,
                            "MEM",
                            Some(mem),
                            disp_mem,
                            MetricKind::Memory,
                            text_buf,
                        );
                        x += seg.width_with_spec(spec);
                    }
                    TaskbarSegmentKind::Gpu => {
                        if let Some(g) = metrics.gpu_pct {
                            draw_taskbar_stack_metric(
                                painter,
                                &t,
                                x,
                                oy,
                                h,
                                spec,
                                cfg.show_labels,
                                "GPU",
                                g,
                                MetricKind::Gpu,
                                text_buf,
                            );
                        }
                        x += seg.width_with_spec(spec);
                    }
                    TaskbarSegmentKind::Disk => {
                        if let Some(d) = metrics.disk_pct {
                            draw_taskbar_stack_metric(
                                painter,
                                &t,
                                x,
                                oy,
                                h,
                                spec,
                                cfg.show_labels,
                                "DSK",
                                d,
                                MetricKind::Disk,
                                text_buf,
                            );
                        }
                        x += seg.width_with_spec(spec);
                    }
                    TaskbarSegmentKind::Net => {
                        let pod_w = spec.net_w + TASKBAR_SPLIT_POD_PAD_X * 2.0;
                        let pod_h = (h - 8.0).max(24.0);
                        let pod_y = oy + (h - pod_h) * 0.5;
                        let pod_r = Rect::new(x, pod_y, pod_w, pod_h);
                        painter.fill_rounded_rect(pod_r, pod_h * 0.5, &t.subtle);
                        painter.stroke_rounded_rect(pod_r, pod_h * 0.5, 1.0, &t.border);
                        draw_taskbar_net_block(
                            painter,
                            &t,
                            x + TASKBAR_SPLIT_POD_PAD_X,
                            oy,
                            h,
                            spec.net_w,
                            cfg.net_speed_order,
                            metrics.rx_bps,
                            metrics.tx_bps,
                            cfg.byte_unit,
                            text_buf,
                        );
                        x += pod_w;
                    }
                }
                prev_is_net = Some(is_net);
            }

            if cfg.show_tray_preview {
                x += TASKBAR_SPLIT_GAP;
                draw_taskbar_tray_badge(painter, &t, x, oy, h);
            }
        }
    }
}

impl FloatingPillView {
    /// Renders a rounded taskbar capsule adapted to the Windows taskbar light/dark theme.
    pub fn paint_taskbar(&mut self, hwnd: HWND, cfg: &TaskbarDisplayConfig, metrics: PillMetrics) {
        self.painter.set_language(velt_core::i18n::current_lang());
        self.painter.set_widget_font_scale(cfg.font_scale_pct);
        let (disp_cpu, disp_mem, cpu, mem) = self.smooth_metrics(metrics.cpu_pct, metrics.mem_pct);
        let bg = if cfg.dark_taskbar {
            D2D1_COLOR_F {
                r: 0.11,
                g: 0.11,
                b: 0.11,
                a: 1.0,
            }
        } else {
            D2D1_COLOR_F {
                r: 0.953,
                g: 0.953,
                b: 0.953,
                a: 1.0,
            }
        };

        if self.painter.begin(hwnd, bg).is_err() {
            return;
        }
        let (w, h) = self.painter.viewport_dip();
        self.width = w;
        self.height = h;
        self.clean_btn_rect = None;

        if taskbar_should_use_constrained(
            cfg,
            metrics.gpu_pct.is_some(),
            metrics.disk_pct.is_some(),
            w,
            h,
        ) {
            let mode = if cfg.dark_taskbar {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let t = Theme::with_custom_accent(
                mode,
                self.theme.accent_color,
                self.theme.custom_accent_hex,
            );
            let capsule = Rect::new(0.5, 0.5, (w - 1.0).max(1.0), (h - 1.0).max(1.0));
            let radius = if cfg.vertical {
                10.0
            } else {
                (capsule.h * 0.5).min(18.0)
            };
            let mut capsule_bg = t.panel;
            capsule_bg.a *= cfg.opacity_pct.clamp(40, 100) as f32 / 100.0;
            self.painter.fill_rounded_rect(capsule, radius, &capsule_bg);
            self.painter
                .stroke_rounded_rect(capsule, radius, 1.0, &t.border_strong);
            self.paint_constrained(
                cfg.metrics,
                cfg.metric_order,
                cfg.net_speed_order,
                cfg.show_labels,
                cfg.byte_unit,
                cfg.vertical,
                false,
                metrics,
                cpu,
                mem,
                t.text_1,
            );
            self.painter.end();
            return;
        }

        let effective_cfg = TaskbarDisplayConfig {
            layout_mode: taskbar_effective_layout_mode(cfg, h),
            ..*cfg
        };
        draw_taskbar_capsule_widget(
            &self.painter,
            &self.theme,
            Rect::new(0.0, 0.0, w, h),
            &effective_cfg,
            metrics,
            disp_cpu,
            disp_mem,
            &mut self.text_buf,
            self.hover.is_some(),
        );
        self.painter.end();
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_constrained(
        &mut self,
        enabled_metrics: MonitorMetrics,
        metric_order: WidgetMetricOrder,
        net_speed_order: NetSpeedOrder,
        show_labels: bool,
        byte_unit: velt_core::ByteUnit,
        vertical: bool,
        allow_extended_metrics: bool,
        metrics: PillMetrics,
        cpu: u8,
        mem: u8,
        text_color: D2D1_COLOR_F,
    ) {
        let mut active = [WidgetMetric::Cpu; 7];
        let mut count = 0usize;
        for &m in metric_order.as_slice() {
            let on = match m {
                WidgetMetric::Cpu => enabled_metrics.has(METRIC_CPU),
                WidgetMetric::Memory => enabled_metrics.has(METRIC_MEM),
                WidgetMetric::Network => enabled_metrics.has(METRIC_NET),
                WidgetMetric::Gpu => enabled_metrics.has(METRIC_GPU) && metrics.gpu_pct.is_some(),
                WidgetMetric::Disk => {
                    enabled_metrics.has(METRIC_DISK) && metrics.disk_pct.is_some()
                }
                WidgetMetric::Npu => {
                    allow_extended_metrics
                        && enabled_metrics.has(velt_core::METRIC_NPU)
                        && metrics.npu_pct.is_some()
                }
                WidgetMetric::Temperature => {
                    allow_extended_metrics && enabled_metrics.has(METRIC_TEMP)
                }
            };
            if on && count < active.len() {
                active[count] = m;
                count += 1;
            }
        }
        if count == 0 {
            return;
        }
        let line_h = (14.5 * self.painter.font_scale()).max(12.0);
        let rows = if vertical {
            count
        } else if self.height >= (line_h * 2.0 + 4.0) {
            2.min(count)
        } else {
            1
        };
        let cols = count.div_ceil(rows);
        let content = Rect::new(
            3.0,
            2.0,
            (self.width - 6.0).max(0.0),
            (self.height - 4.0).max(0.0),
        );
        let cell_w = content.w / cols as f32;
        let cell_h = content.h / rows as f32;
        let ((first_arrow, first_bps), (second_arrow, second_bps)) =
            net_pair_order(net_speed_order, metrics.rx_bps, metrics.tx_bps);
        for (index, &metric) in active[..count].iter().enumerate() {
            let text = match metric {
                WidgetMetric::Cpu => fmt_pill_pct(
                    &mut self.text_buf,
                    if show_labels { "C " } else { "" },
                    metrics.cpu_pct.map(|_| cpu),
                    false,
                ),
                WidgetMetric::Memory => fmt_pill_pct(
                    &mut self.text_buf,
                    if show_labels { "M " } else { "" },
                    mem,
                    false,
                ),
                WidgetMetric::Network => crate::format_text(
                    &mut self.text_buf,
                    format_args!(
                        "{first_arrow}{} {second_arrow}{}",
                        PillRate(first_bps, byte_unit),
                        PillRate(second_bps, byte_unit)
                    ),
                ),
                WidgetMetric::Gpu => crate::format_text(
                    &mut self.text_buf,
                    format_args!(
                        "{}{:.0}%",
                        if show_labels { "G " } else { "" },
                        Fixed::new(metrics.gpu_pct.unwrap_or(0.0).clamp(0.0, 100.0))
                    ),
                ),
                WidgetMetric::Npu => crate::format_text(
                    &mut self.text_buf,
                    format_args!(
                        "{}{:.0}%",
                        if show_labels { "N " } else { "" },
                        Fixed::new(metrics.npu_pct.unwrap_or(0.0).clamp(0.0, 100.0))
                    ),
                ),
                WidgetMetric::Temperature => {
                    fmt_pill_temp(&mut self.text_buf, "", metrics.temp_celsius, "°C")
                }
                WidgetMetric::Disk => crate::format_text(
                    &mut self.text_buf,
                    format_args!(
                        "{}{:.0}%",
                        if show_labels { "D " } else { "" },
                        Fixed::new(metrics.disk_pct.unwrap_or(0.0).clamp(0.0, 100.0))
                    ),
                ),
            };
            let cell = Rect::new(
                content.x + (index % cols) as f32 * cell_w,
                content.y + (index / cols) as f32 * cell_h,
                cell_w,
                cell_h,
            );
            self.painter.draw_fitted_text(text, cell, text_color);
        }
    }
}

fn scalar_metric_value(
    bit: u8,
    cpu: u8,
    mem: u8,
    gpu_pct: Option<f32>,
    disk_pct: Option<f32>,
) -> Option<(&'static str, u8, f32)> {
    match bit {
        METRIC_CPU => Some(("CPU", cpu, cpu as f32)),
        METRIC_MEM => Some(("MEM", mem, mem as f32)),
        METRIC_GPU => gpu_pct.map(|g| {
            let clamped = g.clamp(0.0, 100.0);
            ("GPU", clamped.round() as u8, clamped)
        }),
        METRIC_DISK => disk_pct.map(|d| {
            let clamped = d.clamp(0.0, 100.0);
            ("DSK", clamped.round() as u8, clamped)
        }),
        _ => None,
    }
}

struct PillRate(Option<u64>, velt_core::ByteUnit);

impl fmt::Display for PillRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(rate) => velt_core::write_compact_rate(f, rate, self.1),
            None => f.write_str("—"),
        }
    }
}

pub fn format_pill_rate(bps: u64) -> String {
    PillRate(Some(bps), velt_core::ByteUnit::Legacy).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_core::METRIC_ALL_MASK;

    #[test]
    fn npu_missing_and_idle_have_distinct_labels_in_both_layouts() {
        let mut buf = String::with_capacity(16);
        for compact in [true, false] {
            for (sample, expected) in [
                (None, "—"),
                (Some(0.0), "0%"),
                (Some(63.8), "64%"),
                (None, "—"),
                (Some(f32::NAN), "—"),
                (Some(-1.0), "—"),
            ] {
                let label = npu_label(&mut buf, sample, compact);
                assert_eq!(label.trim_start_matches('N').trim(), expected);
            }
        }
    }

    #[test]
    fn isolated_network_pill_distinguishes_idle_and_missing_in_all_units() {
        use velt_core::ByteUnit;
        for unit in [ByteUnit::BinaryIec, ByteUnit::DecimalSi, ByteUnit::Legacy] {
            assert_eq!(PillRate(None, unit).to_string(), "—");
            assert_eq!(PillRate(Some(0), unit).to_string(), "0B");
        }
    }

    #[test]
    fn pill_rates_follow_byte_unit_setting() {
        use velt_core::ByteUnit;
        assert_eq!(
            PillRate(Some(1_048_576), ByteUnit::BinaryIec).to_string(),
            "1.0Mi"
        );
        assert_eq!(
            PillRate(Some(1_000_000), ByteUnit::DecimalSi).to_string(),
            "1.0M"
        );
        assert_eq!(PillRate(Some(1024), ByteUnit::BinaryIec).to_string(), "1Ki");
        assert_eq!(PillRate(Some(1000), ByteUnit::DecimalSi).to_string(), "1K");
        assert_eq!(PillRate(Some(512), ByteUnit::Legacy).to_string(), "512B");
    }

    #[test]
    fn independent_cpu_and_memory_alert_thresholds() {
        let t = Theme::dark();
        crate::components::widgets::set_alert_thresholds(90, 60);
        assert!(color_eq(
            crate::components::widgets::threshold_cpu_color(&t, 70.0, t.accent),
            t.accent
        ));
        assert!(color_eq(
            crate::components::widgets::threshold_mem_color(&t, 70.0, t.accent),
            t.amber
        ));
        assert!(color_eq(status_dot_color(&t, 70.0, 30.0), t.accent));
        assert!(color_eq(status_dot_color(&t, 30.0, 65.0), t.amber));
        assert!(color_eq(status_dot_color(&t, 30.0, 80.0), t.danger));
        assert!(color_eq(
            crate::components::widgets::threshold_metric_color_for(
                &t,
                MetricKind::Cpu,
                70.0,
                t.accent
            ),
            t.accent
        ));
        assert!(color_eq(
            crate::components::widgets::threshold_metric_color_for(
                &t,
                MetricKind::Memory,
                70.0,
                t.accent
            ),
            t.amber
        ));
        crate::components::widgets::set_alert_thresholds(75, 75);
    }

    #[test]
    fn pill_dimensions_vary_across_styles_gpu_and_disk() {
        let mut cfg = PillDisplayConfig {
            metrics: MonitorMetrics::from_bits(METRIC_ALL_MASK),
            ..Default::default()
        };
        let (cw_base, ch) = pill_dimensions(&cfg, false, false);
        assert_eq!(ch, PILL_COMPACT_H);
        let (cw_gpu, _) = pill_dimensions(&cfg, true, false);
        let (cw_both, _) = pill_dimensions(&cfg, true, true);
        assert!(cw_gpu > cw_base);
        assert!(cw_both > cw_gpu);

        cfg.style = PillStyle::Card;
        let (_, card_h) = pill_dimensions(&cfg, true, true);
        assert_eq!(card_h, PILL_CARD_H);

        cfg.style = PillStyle::Micro;
        let (mw_base, micro_h) = pill_dimensions(&cfg, false, false);
        let (mw_both, _) = pill_dimensions(&cfg, true, true);
        assert_eq!(micro_h, PILL_MICRO_H);
        assert!(mw_both > mw_base);
    }

    #[test]
    fn status_dot_color_follows_usage_thresholds() {
        let t = Theme::light();
        let normal = status_dot_color(&t, 20.0, 50.0);
        assert_eq!(normal.r, t.accent.r);
        let warn = status_dot_color(&t, 76.0, 50.0);
        assert_eq!(warn.r, t.amber.r);
        let crit = status_dot_color(&t, 40.0, 91.0);
        assert_eq!(crit.r, t.danger.r);
    }

    #[test]
    fn taskbar_dual_row_columns_pack_enabled_metrics_dynamically() {
        // Default DualRow: CPU + MEM + NET => 2 columns: Pair(CPU, MEM) + Net
        let dual_default = TaskbarDisplayConfig {
            layout_mode: TaskbarLayoutMode::DualRow,
            ..Default::default()
        };
        let (cols, n) = taskbar_columns(MonitorMetrics::DEFAULT_TASKBAR, true, true);
        assert_eq!(n, 2);
        assert_eq!(
            cols[0],
            Some(TaskbarColumn::Pair(METRIC_CPU, Some(METRIC_MEM)))
        );
        assert_eq!(cols[1], Some(TaskbarColumn::Net));
        let default_w = taskbar_dimensions(&dual_default, true, true).0;
        assert_eq!(
            default_w,
            TASKBAR_DUAL_LEADING_W
                + TASKBAR_PAIR_COL_W
                + TASKBAR_SEP_W
                + TASKBAR_NET_COL_W
                + TASKBAR_PAD_RIGHT
        );

        // All 5 metrics in default order (CPU, MEM, NET, GPU, DISK) => 3 columns: Pair(CPU, MEM), Net, Pair(GPU, DISK)
        let all_cfg = TaskbarDisplayConfig {
            metrics: MonitorMetrics::from_bits(METRIC_ALL_MASK),
            layout_mode: TaskbarLayoutMode::DualRow,
            ..Default::default()
        };
        let (all_cols, all_n) = taskbar_columns(all_cfg.metrics, true, true);
        assert_eq!(all_n, 3);
        assert_eq!(all_cols[1], Some(TaskbarColumn::Net));
        assert_eq!(
            all_cols[2],
            Some(TaskbarColumn::Pair(METRIC_GPU, Some(METRIC_DISK)))
        );
        let all_w = taskbar_dimensions(&all_cfg, true, true).0;
        assert!(all_w > default_w);

        // Single metric (CPU only) => 1 compact column without trailing whitespace
        let cpu_only = TaskbarDisplayConfig {
            metrics: MonitorMetrics::from_bits(METRIC_CPU),
            layout_mode: TaskbarLayoutMode::DualRow,
            ..Default::default()
        };
        let (one_cols, one_n) = taskbar_columns(cpu_only.metrics, true, true);
        assert_eq!(one_n, 1);
        assert_eq!(one_cols[0], Some(TaskbarColumn::Pair(METRIC_CPU, None)));
        assert_eq!(
            taskbar_dimensions(&cpu_only, true, true),
            (
                TASKBAR_DUAL_LEADING_W + TASKBAR_PAIR_COL_W + TASKBAR_PAD_RIGHT,
                TASKBAR_BAND_H
            )
        );

        // Net only => 1 net column
        let net_only = TaskbarDisplayConfig {
            metrics: MonitorMetrics::from_bits(METRIC_NET),
            layout_mode: TaskbarLayoutMode::DualRow,
            ..Default::default()
        };
        assert_eq!(
            taskbar_dimensions(&net_only, true, true),
            (
                TASKBAR_DUAL_LEADING_W + TASKBAR_NET_COL_W + TASKBAR_PAD_RIGHT,
                TASKBAR_BAND_H
            )
        );

        // Vertical taskbar stays narrow and grows vertically
        let vert_cfg = TaskbarDisplayConfig {
            vertical: true,
            ..all_cfg
        };
        let (vw, vh) = taskbar_dimensions(&vert_cfg, true, true);
        assert_eq!(vw, TASKBAR_VERTICAL_W);
        assert!(vh > vw);
    }

    #[test]
    fn taskbar_all_modes_pack_exact_widths_with_zero_unused_whitespace() {
        // Default mode is CompactSingle (minimalist capsule)
        let default_cfg = TaskbarDisplayConfig::default();
        assert_eq!(default_cfg.layout_mode, TaskbarLayoutMode::CompactSingle);

        // CompactSingle default (CPU + MEM + NET): exact sum of leading + 3 segments + 2 seps + pad_r
        let (w_def, h_def) = taskbar_dimensions(&default_cfg, true, true);
        assert_eq!(h_def, TASKBAR_BAND_H);
        assert_eq!(
            w_def,
            TASKBAR_LEADING_W
                + TASKBAR_BAR_METRIC_W * 2.0
                + TASKBAR_NET_COL_W
                + TASKBAR_SEP_W * 2.0
                + TASKBAR_PAD_RIGHT
        );

        // CompactSingle full (CPU + MEM + NET + GPU + DISK) + tray preview
        let full_cfg = TaskbarDisplayConfig {
            metrics: MonitorMetrics::from_bits(METRIC_ALL_MASK),
            layout_mode: TaskbarLayoutMode::CompactSingle,
            show_tray_preview: true,
            ..Default::default()
        };
        let (w_full, h_full) = taskbar_dimensions(&full_cfg, true, true);
        assert_eq!(h_full, TASKBAR_BAND_H);
        assert_eq!(
            w_full,
            TASKBAR_LEADING_W
                + TASKBAR_BAR_METRIC_W * 2.0
                + TASKBAR_NET_COL_W
                + TASKBAR_STACK_METRIC_W * 2.0
                + TASKBAR_SEP_W * 4.0
                + TASKBAR_SEP_W
                + TASKBAR_TRAY_BADGE_W
                + TASKBAR_PAD_RIGHT
        );

        // SplitDual (CPU + MEM + NET): scalar zone + split gap + net inset pod + right pad
        let split_cfg = TaskbarDisplayConfig {
            metrics: MonitorMetrics::DEFAULT_TASKBAR,
            layout_mode: TaskbarLayoutMode::SplitDual,
            ..Default::default()
        };
        let (w_split, h_split) = taskbar_dimensions(&split_cfg, true, true);
        assert_eq!(h_split, TASKBAR_BAND_H);
        assert_eq!(
            w_split,
            TASKBAR_LEADING_W
                + TASKBAR_BAR_METRIC_W * 2.0
                + TASKBAR_SEP_W
                + TASKBAR_SPLIT_GAP
                + (TASKBAR_NET_COL_W + TASKBAR_SPLIT_POD_PAD_X * 2.0)
                + 8.0
        );

        // SplitDual CPU-only collapses net zone completely (no empty pod whitespace)
        let split_cpu = TaskbarDisplayConfig {
            metrics: MonitorMetrics::from_bits(METRIC_CPU),
            layout_mode: TaskbarLayoutMode::SplitDual,
            ..Default::default()
        };
        let (w_split_cpu, _) = taskbar_dimensions(&split_cpu, true, true);
        assert_eq!(
            w_split_cpu,
            TASKBAR_LEADING_W + TASKBAR_BAR_METRIC_W + TASKBAR_PAD_RIGHT
        );

        // SplitDual NET-only collapses scalar zone completely (no negative or extra gap)
        let split_net = TaskbarDisplayConfig {
            metrics: MonitorMetrics::from_bits(METRIC_NET),
            layout_mode: TaskbarLayoutMode::SplitDual,
            ..Default::default()
        };
        let (w_split_net, _) = taskbar_dimensions(&split_net, true, true);
        assert_eq!(
            w_split_net,
            TASKBAR_LEADING_W + (TASKBAR_NET_COL_W + TASKBAR_SPLIT_POD_PAD_X * 2.0) + 8.0
        );

        // Empty metrics stays compact across all 3 horizontal modes
        for mode in [
            TaskbarLayoutMode::CompactSingle,
            TaskbarLayoutMode::DualRow,
            TaskbarLayoutMode::SplitDual,
        ] {
            let empty_cfg = TaskbarDisplayConfig {
                metrics: MonitorMetrics::from_bits(0),
                layout_mode: mode,
                ..Default::default()
            };
            let (ew, eh) = taskbar_dimensions(&empty_cfg, true, true);
            assert_eq!((ew, eh), (68.0, TASKBAR_BAND_H));
        }
    }

    #[test]
    fn taskbar_capsule_labels_and_values_never_truncate_across_dpis() {
        for dpi in [96_u32, 120, 144, 192] {
            let painter = Painter::new(dpi, 100).expect("painter init");
            for label in ["CPU", "MEM", "GPU", "DSK"] {
                let w = painter.measure_text_width(label, FontStyle::Small);
                assert!(
                    w <= TASKBAR_LABEL_W,
                    "label '{label}' width {w:.2} exceeds TASKBAR_LABEL_W ({TASKBAR_LABEL_W}) at {dpi} DPI"
                );
                assert!(
                    w <= TASKBAR_STACK_METRIC_W,
                    "label '{label}' width {w:.2} exceeds TASKBAR_STACK_METRIC_W ({TASKBAR_STACK_METRIC_W}) at {dpi} DPI"
                );
            }
            for pct in ["0%", "8%", "61%", "99%", "100%"] {
                let w_mono = painter.measure_text_width(pct, FontStyle::Mono);
                let w_small = painter.measure_text_width(pct, FontStyle::SmallMono);
                assert!(
                    w_mono <= TASKBAR_PCT_W,
                    "pct '{pct}' Mono width {w_mono:.2} exceeds TASKBAR_PCT_W ({TASKBAR_PCT_W}) at {dpi} DPI"
                );
                assert!(
                    w_small <= TASKBAR_PCT_W,
                    "pct '{pct}' SmallMono width {w_small:.2} exceeds TASKBAR_PCT_W ({TASKBAR_PCT_W}) at {dpi} DPI"
                );
                assert!(
                    w_mono <= TASKBAR_STACK_METRIC_W,
                    "pct '{pct}' Mono width {w_mono:.2} exceeds TASKBAR_STACK_METRIC_W ({TASKBAR_STACK_METRIC_W}) at {dpi} DPI"
                );
            }
            for rate in [
                "↓ 0B",
                "↑ 2K",
                "↓ 1.8M",
                "↑ 236K",
                "↓ 999MB",
                "↓ 999.9Mi",
                "↑ 999.9Mi",
            ] {
                let w = painter.measure_text_width(rate, FontStyle::SmallMono);
                assert!(
                    w <= TASKBAR_NET_COL_W,
                    "rate '{rate}' width {w:.2} exceeds TASKBAR_NET_COL_W ({TASKBAR_NET_COL_W}) at {dpi} DPI"
                );
            }
            const {
                assert!(TASKBAR_LABEL_W + TASKBAR_PCT_W <= TASKBAR_BAR_METRIC_W);
                assert!(TASKBAR_LABEL_W + TASKBAR_PCT_W <= TASKBAR_PAIR_COL_W);
            }
        }
    }

    #[test]
    fn widget_density_labels_and_custom_order_affect_layout_predictably() {
        let base_pill = PillDisplayConfig::default();
        let compact_pill = PillDisplayConfig {
            density: WidgetDensity::Compact,
            ..base_pill
        };
        let comfy_pill = PillDisplayConfig {
            density: WidgetDensity::Comfortable,
            ..base_pill
        };
        let no_labels_pill = PillDisplayConfig {
            show_labels: false,
            ..base_pill
        };
        let (cw, ch) = pill_dimensions(&compact_pill, true, true);
        let (sw, sh) = pill_dimensions(&base_pill, true, true);
        let (lw, lh) = pill_dimensions(&comfy_pill, true, true);
        let (nlw, nlh) = pill_dimensions(&no_labels_pill, true, true);
        assert!(cw < sw && sw < lw);
        assert!(ch < sh && sh < lh);
        assert!(nlw < sw && nlh == sh);

        let base_tb = TaskbarDisplayConfig::default();
        let compact_tb = TaskbarDisplayConfig {
            density: WidgetDensity::Compact,
            ..base_tb
        };
        let comfy_tb = TaskbarDisplayConfig {
            density: WidgetDensity::Comfortable,
            ..base_tb
        };
        let no_labels_tb = TaskbarDisplayConfig {
            show_labels: false,
            ..base_tb
        };
        let (tcw, tch) = taskbar_dimensions(&compact_tb, true, true);
        let (tsw, tsh) = taskbar_dimensions(&base_tb, true, true);
        let (tlw, tlh) = taskbar_dimensions(&comfy_tb, true, true);
        let (tnlw, tnlh) = taskbar_dimensions(&no_labels_tb, true, true);
        assert!(tcw < tsw && tsw < tlw);
        assert!(tch < tsh && tsh < tlh);
        assert!(tnlw < tsw && tnlh == tsh);

        let custom_order = WidgetMetricOrder::normalize(&[
            WidgetMetric::Network,
            WidgetMetric::Gpu,
            WidgetMetric::Cpu,
        ]);
        let (segs, n) = taskbar_compact_segments_ordered(
            MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET | METRIC_GPU),
            custom_order,
            true,
            true,
        );
        assert_eq!(n, 3);
        assert_eq!(segs[0], Some(TaskbarSegmentKind::Net));
        assert_eq!(segs[1], Some(TaskbarSegmentKind::Gpu));
        assert_eq!(segs[2], Some(TaskbarSegmentKind::Cpu));

        let (cols, cn) = taskbar_columns_ordered(
            MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET | METRIC_GPU),
            custom_order,
            true,
            true,
        );
        assert_eq!(cn, 2);
        assert_eq!(cols[0], Some(TaskbarColumn::Net));
        assert_eq!(
            cols[1],
            Some(TaskbarColumn::Pair(METRIC_GPU, Some(METRIC_CPU)))
        );

        // Network between two scalars produces 3 ordered columns (F5).
        let mid_net_order = WidgetMetricOrder::normalize(&[
            WidgetMetric::Cpu,
            WidgetMetric::Network,
            WidgetMetric::Memory,
        ]);
        let (mid_cols, mid_n) = taskbar_columns_ordered(
            MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET | METRIC_MEM),
            mid_net_order,
            true,
            true,
        );
        assert_eq!(mid_n, 3);
        assert_eq!(mid_cols[0], Some(TaskbarColumn::Pair(METRIC_CPU, None)));
        assert_eq!(mid_cols[1], Some(TaskbarColumn::Net));
        assert_eq!(mid_cols[2], Some(TaskbarColumn::Pair(METRIC_MEM, None)));

        // Card footer text stays strictly inside card height across all densities (F6).
        for density in [
            WidgetDensity::Compact,
            WidgetDensity::Standard,
            WidgetDensity::Comfortable,
        ] {
            let cspec = card_layout_spec(density);
            assert!(
                cspec.foot_text_y + cspec.foot_text_h <= cspec.h - 4.0,
                "Card footer overflow for {density:?}: {} > {}",
                cspec.foot_text_y + cspec.foot_text_h,
                cspec.h - 4.0
            );
        }

        // Vertical taskbar scales width and height with WidgetDensity (F9).
        let v_compact = TaskbarDisplayConfig {
            vertical: true,
            density: WidgetDensity::Compact,
            ..base_tb
        };
        let v_std = TaskbarDisplayConfig {
            vertical: true,
            density: WidgetDensity::Standard,
            ..base_tb
        };
        let v_comfy = TaskbarDisplayConfig {
            vertical: true,
            density: WidgetDensity::Comfortable,
            ..base_tb
        };
        let (vcw, vch) = taskbar_dimensions(&v_compact, true, true);
        let (vsw, vsh) = taskbar_dimensions(&v_std, true, true);
        let (vlw, vlh) = taskbar_dimensions(&v_comfy, true, true);
        assert!(vcw < vsw && vsw < vlw);
        assert!(vch < vsh && vsh < vlh);
    }

    #[test]
    fn net_pair_order_respects_upload_and_download_top() {
        let rx = Some(1_887_436); // 1.8M
        let tx = Some(241_664); // 236K
        assert_eq!(
            net_pair_order(NetSpeedOrder::UploadTop, rx, tx),
            (("↑", tx), ("↓", rx))
        );
        assert_eq!(
            net_pair_order(NetSpeedOrder::DownloadTop, rx, tx),
            (("↓", rx), ("↑", tx))
        );
        assert_eq!(
            net_pair_order(NetSpeedOrder::UploadTop, None, Some(0)),
            (("↑", Some(0)), ("↓", None))
        );
        assert_eq!(
            net_pair_order(NetSpeedOrder::DownloadTop, None, Some(0)),
            (("↓", None), ("↑", Some(0)))
        );
    }

    #[test]
    fn net_speed_order_changes_rendered_output_across_all_pill_and_taskbar_modes()
    -> Result<(), Box<dyn std::error::Error>> {
        use windows::Win32::Graphics::Direct2D::Common::{
            D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
        };
        use windows::Win32::Graphics::Direct2D::{
            D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        };
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
        use windows::Win32::Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
            WICBitmapCacheOnLoad,
        };
        use windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        };

        // SAFETY: COM STA initialization is safe and idempotent on the test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // SAFETY: Creating the standard Windows WIC factory after COM init.
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };

        let render_pixels = |w: f32,
                             h: f32,
                             draw_fn: &dyn Fn(&Painter, Rect, &mut String)|
         -> Result<Vec<u8>, Box<dyn std::error::Error>> {
            let px_w = w.ceil().max(1.0) as u32;
            let px_h = h.ceil().max(1.0) as u32;
            let mut painter = Painter::new(96, 100)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            // SAFETY: WIC factory and D2D factory are valid for the lifetime of this call.
            let (bmp, rt) = unsafe {
                let bmp = wic.CreateBitmap(
                    px_w,
                    px_h,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapCacheOnLoad,
                )?;
                let rt = painter
                    .d2d_factory()
                    .CreateWicBitmapRenderTarget(&bmp, &props)?;
                (bmp, rt)
            };
            let bg = D2D1_COLOR_F {
                r: 0.10,
                g: 0.11,
                b: 0.12,
                a: 1.0,
            };
            painter.begin_offscreen(rt, px_w, px_h, bg)?;
            let mut buf = String::with_capacity(64);
            draw_fn(&painter, Rect::new(0.0, 0.0, w, h), &mut buf);
            painter.end_offscreen()?;

            let stride = px_w * 4;
            let mut pixels = vec![0u8; (stride * px_h) as usize];
            // SAFETY: Buffer size matches stride * px_h for the 32bpp PBGRA WIC bitmap.
            unsafe { bmp.CopyPixels(std::ptr::null(), stride, &mut pixels)? };
            Ok(pixels)
        };

        let theme = Theme::dark();
        let metrics = PillMetrics {
            cpu_pct: Some(34.0),
            mem_pct: 61.0,
            mem_used_bytes: 9_800_000_000,
            rx_bps: Some(1_887_436), // 1.8M
            tx_bps: Some(241_664),   // 236K
            gpu_pct: Some(22.0),
            npu_pct: None,
            disk_pct: Some(14.0),
            temp_celsius: Some(54),
            cpu_spark: [20.0; 16],
        };

        for style in [
            PillStyle::Compact,
            PillStyle::Card,
            PillStyle::Micro,
            PillStyle::Ring,
        ] {
            let up_cfg = PillDisplayConfig {
                style,
                metrics: MonitorMetrics(velt_core::FLOATING_SUPPORTED_METRICS),
                net_speed_order: NetSpeedOrder::UploadTop,
                ..PillDisplayConfig::default()
            };
            let down_cfg = PillDisplayConfig {
                net_speed_order: NetSpeedOrder::DownloadTop,
                ..up_cfg
            };
            let (w, h) = pill_dimensions(&up_cfg, true, true);
            let up_px = render_pixels(w, h, &|p, r, buf| {
                draw_floating_pill_widget(
                    p, &theme, r, &up_cfg, metrics, 34.0, 61.0, buf, None, None,
                );
            })?;
            let down_px = render_pixels(w, h, &|p, r, buf| {
                draw_floating_pill_widget(
                    p, &theme, r, &down_cfg, metrics, 34.0, 61.0, buf, None, None,
                );
            })?;
            assert_ne!(
                up_px, down_px,
                "Floating Pill style {style:?} must render differently for UploadTop vs DownloadTop"
            );
        }

        for (layout_mode, vertical) in [
            (TaskbarLayoutMode::CompactSingle, false),
            (TaskbarLayoutMode::DualRow, false),
            (TaskbarLayoutMode::SplitDual, false),
            (TaskbarLayoutMode::CompactSingle, true),
        ] {
            let up_cfg = TaskbarDisplayConfig {
                layout_mode,
                vertical,
                metrics: MonitorMetrics(velt_core::TASKBAR_SUPPORTED_METRICS),
                net_speed_order: NetSpeedOrder::UploadTop,
                ..TaskbarDisplayConfig::default()
            };
            let down_cfg = TaskbarDisplayConfig {
                net_speed_order: NetSpeedOrder::DownloadTop,
                ..up_cfg
            };
            let (w, h) = taskbar_dimensions(&up_cfg, true, true);
            let up_px = render_pixels(w, h, &|p, r, buf| {
                draw_taskbar_capsule_widget(p, &theme, r, &up_cfg, metrics, 34.0, 61.0, buf, false);
            })?;
            let down_px = render_pixels(w, h, &|p, r, buf| {
                draw_taskbar_capsule_widget(
                    p, &theme, r, &down_cfg, metrics, 34.0, 61.0, buf, false,
                );
            })?;
            assert_ne!(
                up_px, down_px,
                "Taskbar widget ({layout_mode:?}, vertical={vertical}) must render differently for UploadTop vs DownloadTop"
            );
        }

        Ok(())
    }
}

#[test]
fn meter_fix_pill_unknown_not_zero() {
    let mut out = String::new();
    assert_eq!(fmt_pill_pct(&mut out, "C ", None, false), "C —");
    assert_eq!(fmt_pill_pct(&mut out, "", Some(0), false), "0%");
    assert_eq!(fmt_pill_pct(&mut out, "", Some(100), false), "100%");
}

#[test]
fn pill_time_constant_ema_is_frame_rate_invariant_and_clamped() {
    assert_eq!(pill_ema_alpha(0.0), 0.0);
    assert_eq!(pill_ema_alpha(-0.5), 0.0);
    assert_eq!(pill_ema_alpha(f32::NAN), 0.0);
    // At dt = tau (0.18s), alpha = 1 - e^-1 ≈ 0.6321.
    let at_tau = pill_ema_alpha(PILL_EMA_TAU_SECS);
    assert!((at_tau - (1.0 - (-1.0_f32).exp())).abs() < 1e-4);
    // Clamping dt > 1.0s yields identical alpha to dt = 1.0s.
    assert!((pill_ema_alpha(5.0) - pill_ema_alpha(1.0)).abs() < 1e-6);

    // 10 steps of 0.018s (total 0.18s) should converge identically to 1 step of 0.18s.
    let mut multi_step = 0.0_f32;
    let a_small = pill_ema_alpha(0.018);
    for _ in 0..10 {
        multi_step += (100.0 - multi_step) * a_small;
    }
    let single_step = 100.0 * pill_ema_alpha(0.18);
    assert!((multi_step - single_step).abs() < 1e-3);
}

#[test]
fn taskbar_font_scale_grows_dimensions_across_layouts_and_caps_height() {
    for mode in [
        TaskbarLayoutMode::CompactSingle,
        TaskbarLayoutMode::DualRow,
        TaskbarLayoutMode::SplitDual,
    ] {
        let base = TaskbarDisplayConfig {
            layout_mode: mode,
            font_scale_pct: 100,
            ..TaskbarDisplayConfig::default()
        };
        let medium = TaskbarDisplayConfig {
            font_scale_pct: 130,
            ..base
        };
        let large = TaskbarDisplayConfig {
            font_scale_pct: 150,
            ..base
        };
        let (w100, h100) = taskbar_dimensions(&base, true, true);
        let (w130, h130) = taskbar_dimensions(&medium, true, true);
        let (w150, h150) = taskbar_dimensions(&large, true, true);
        assert!(w130 > w100 && w150 > w130);
        assert!(h130 >= h100 && h150 >= h130 && h150 <= 44.0);
    }

    let v100 = taskbar_dimensions(
        &TaskbarDisplayConfig {
            vertical: true,
            font_scale_pct: 100,
            ..TaskbarDisplayConfig::default()
        },
        true,
        false,
    );
    let v150 = taskbar_dimensions(
        &TaskbarDisplayConfig {
            vertical: true,
            font_scale_pct: 150,
            ..TaskbarDisplayConfig::default()
        },
        true,
        false,
    );
    assert!(v150.0 > v100.0 && v150.1 > v100.1);
}

#[test]
fn taskbar_40dip_height_with_scaled_font_avoids_unnecessary_constrained_fallback() {
    for scale in [100u8, 130, 150] {
        for mode in [
            TaskbarLayoutMode::CompactSingle,
            TaskbarLayoutMode::DualRow,
            TaskbarLayoutMode::SplitDual,
        ] {
            let cfg = TaskbarDisplayConfig {
                layout_mode: mode,
                font_scale_pct: scale,
                show_tray_preview: true,
                ..TaskbarDisplayConfig::default()
            };
            let effective = taskbar_effective_layout_mode(&cfg, 40.0);
            if mode == TaskbarLayoutMode::DualRow && scale >= 130 {
                // 2 scaled rows exceed 40 DIP, so DualRow cleanly degrades to CompactSingle
                // while keeping normal layout and tray preview.
                assert_eq!(effective, TaskbarLayoutMode::CompactSingle);
            } else {
                assert_eq!(effective, mode);
            }
            // With sufficient width at standard 40 DIP taskbar height, must NOT drop into constrained.
            assert!(!taskbar_should_use_constrained(
                &cfg, true, true, 600.0, 40.0
            ));
            // With insufficient width, MUST use constrained.
            assert!(taskbar_should_use_constrained(&cfg, true, true, 80.0, 40.0));
        }
    }
}

#[test]
fn pill_temp_formatter_shows_dash_when_missing_instead_of_fake_value() {
    let mut buf = String::new();
    assert_eq!(fmt_pill_temp(&mut buf, "", None, "°"), "—");
    assert_eq!(fmt_pill_temp(&mut buf, "· ", None, "°C"), "· —");
    assert_eq!(fmt_pill_temp(&mut buf, "", None, "°C"), "—");
    assert_eq!(fmt_pill_temp(&mut buf, "", Some(64), "°C"), "64°C");
    assert_eq!(fmt_pill_temp(&mut buf, "· ", Some(64), "°C"), "· 64°C");
}
