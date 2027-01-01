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
use crate::theme::{MetricKind, Theme, ThemeMode, ThemeStyle};

#[path = "pill_motion.rs"]
mod motion;
pub(crate) use motion::TaskbarReadoutMotion;
pub use motion::{
    PillAnchor, PillFace, PillTransition, TaskbarFace, TaskbarFrame, TaskbarTransition,
    pill_window_radius,
};
use motion::{TaskbarLayoutCache, taskbar_clear_color};
#[cfg(all(
    test,
    feature = "theme-paper",
    feature = "theme-neutral",
    feature = "theme-fluent"
))]
pub(crate) use motion::{audit_floating_frame, audit_taskbar_frame};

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
pub(crate) const TASKBAR_PREVIEW_SPACE: f32 = TASKBAR_TRAY_BADGE_W + 8.0;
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
    theme: Theme,
    cfg: &TaskbarDisplayConfig,
    has_gpu_sample: bool,
    has_disk_sample: bool,
    w: f32,
    h: f32,
) -> bool {
    if !cfg.vertical && h + 0.5 < 24.0 {
        return true;
    }
    let effective = taskbar_config_for_height(cfg, h);
    let ideal = taskbar_dimensions_for_theme(&theme, &effective, has_gpu_sample, has_disk_sample);
    w + 0.5 < ideal.0 || cfg.vertical && h + 0.5 < ideal.1
}
#[cfg(feature = "plus")]
fn fmt_pill_power<'a>(buf: &'a mut String, prefix: &str, watts: Option<f32>) -> &'a str {
    match watts {
        Some(w) if w.is_finite() => {
            let rounded = w.max(0.0).round() as u32;
            crate::format_text(buf, format_args!("{prefix}{rounded}W"))
        }
        _ => crate::format_text(buf, format_args!("{prefix}—")),
    }
}

#[cfg(feature = "plus")]
fn fmt_pill_fan<'a>(
    buf: &'a mut String,
    prefix: &str,
    rpm: Option<u32>,
    pct: Option<u8>,
) -> &'a str {
    match (rpm, pct) {
        (Some(r), _) if r >= 10_000 => {
            crate::format_text(buf, format_args!("{prefix}{:.1}k", r as f32 / 1000.0))
        }
        (Some(r), _) => crate::format_text(buf, format_args!("{prefix}{r}")),
        (None, Some(p)) => crate::format_text(buf, format_args!("{prefix}{p}%")),
        (None, None) => crate::format_text(buf, format_args!("{prefix}—")),
    }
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
        #[cfg(feature = "plus")]
        (WidgetMetric::Power, WidgetDensity::Compact, _) => 44.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Power, WidgetDensity::Standard, _) => 50.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Power, WidgetDensity::Comfortable, _) => 56.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Fan, WidgetDensity::Compact, _) => 46.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Fan, WidgetDensity::Standard, _) => 52.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Fan, WidgetDensity::Comfortable, _) => 58.0,
        #[cfg(not(feature = "plus"))]
        #[allow(unreachable_patterns)]
        _ => 46.0,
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
        #[cfg(feature = "plus")]
        (WidgetMetric::Power, WidgetDensity::Compact, _) => 40.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Power, WidgetDensity::Standard, _) => 44.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Power, WidgetDensity::Comfortable, _) => 48.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Fan, WidgetDensity::Compact, _) => 40.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Fan, WidgetDensity::Standard, _) => 44.0,
        #[cfg(feature = "plus")]
        (WidgetMetric::Fan, WidgetDensity::Comfortable, _) => 48.0,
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
    Pair(velt_core::MetricMask, Option<velt_core::MetricMask>),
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
) -> ([Option<TaskbarColumn>; MAX_TASKBAR_COLUMNS], usize) {
    taskbar_columns_ordered(
        metrics,
        WidgetMetricOrder::default(),
        has_gpu_sample,
        has_disk_sample,
    )
}

// The network column can split two odd runs of scalar readings.
const MAX_TASKBAR_COLUMNS: usize = velt_core::WIDGET_METRIC_COUNT / 2 + 2;

fn taskbar_metric_visible(metric: WidgetMetric, gpu: bool, disk: bool) -> bool {
    metric.bit() & velt_core::TASKBAR_SUPPORTED_METRICS != 0
        && match metric {
            WidgetMetric::Gpu => gpu,
            WidgetMetric::Disk => disk,
            _ => true,
        }
}

/// Packs enabled metrics into compact dual-row columns respecting `metric_order` without heap allocation.
pub fn taskbar_columns_ordered(
    metrics: MonitorMetrics,
    metric_order: WidgetMetricOrder,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> ([Option<TaskbarColumn>; MAX_TASKBAR_COLUMNS], usize) {
    let mut cols = [None; MAX_TASKBAR_COLUMNS];
    let mut count = 0usize;
    let mut pending_scalar = None;
    for &metric in metric_order.as_slice() {
        let bit = metric.bit();
        if !metrics.has(bit) || !taskbar_metric_visible(metric, has_gpu_sample, has_disk_sample) {
            continue;
        }
        if metric == WidgetMetric::Network {
            if let Some(first) = pending_scalar.take() {
                cols[count] = Some(TaskbarColumn::Pair(first, None));
                count += 1;
            }
            cols[count] = Some(TaskbarColumn::Net);
            count += 1;
        } else if let Some(first) = pending_scalar.take() {
            cols[count] = Some(TaskbarColumn::Pair(first, Some(bit)));
            count += 1;
        } else {
            pending_scalar = Some(bit);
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
    #[cfg(feature = "plus")]
    Sensor(WidgetMetric),
}

impl TaskbarSegmentKind {
    pub const fn width(self) -> f32 {
        match self {
            Self::Cpu | Self::Mem => TASKBAR_BAR_METRIC_W,
            Self::Net => TASKBAR_NET_COL_W,
            Self::Gpu | Self::Disk => TASKBAR_STACK_METRIC_W,
            #[cfg(feature = "plus")]
            Self::Sensor(_) => TASKBAR_STACK_METRIC_W,
        }
    }

    const fn width_with_spec(self, spec: TaskbarMetricsSpec) -> f32 {
        match self {
            Self::Cpu | Self::Mem => spec.bar_w,
            Self::Net => spec.net_w,
            Self::Gpu | Self::Disk => spec.stack_w,
            #[cfg(feature = "plus")]
            Self::Sensor(_) => spec.stack_w,
        }
    }
}

/// Returns enabled horizontal taskbar segments strictly following `metric_order` without heap allocation.
pub fn taskbar_compact_segments_ordered(
    metrics: MonitorMetrics,
    metric_order: WidgetMetricOrder,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> (
    [Option<TaskbarSegmentKind>; velt_core::WIDGET_METRIC_COUNT],
    usize,
) {
    let mut segs = [None; velt_core::WIDGET_METRIC_COUNT];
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
            #[cfg(feature = "plus")]
            WidgetMetric::Temperature | WidgetMetric::Power | WidgetMetric::Fan => {
                Some(TaskbarSegmentKind::Sensor(metric))
            }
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
            let avail = taskbar_metric_visible(metric, has_gpu_sample, has_disk_sample);
            let seg_h = if metric == WidgetMetric::Network {
                net_h
            } else {
                scalar_h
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
        let extra = if cfg.show_tray_preview {
            TASKBAR_PREVIEW_SPACE
        } else {
            0.0
        };
        return (vspec.width, h.max(44.0) + extra);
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

/// Card and Ring reserve their main area for the first two selected readings.
/// Network needs a two-rate row; additional readings flow into the footer.
fn dashboard_metrics(
    cfg: &PillDisplayConfig,
) -> ([WidgetMetric; velt_core::WIDGET_METRIC_COUNT], usize) {
    let mut keys = [WidgetMetric::Cpu; velt_core::WIDGET_METRIC_COUNT];
    let mut n = 0;
    for &metric in cfg.metric_order.as_slice() {
        if metric != WidgetMetric::Network && cfg.metrics.has(metric.bit()) {
            keys[n] = metric;
            n += 1;
        }
    }
    (keys, n)
}

fn dashboard_extra_height(cfg: &PillDisplayConfig) -> f32 {
    let (_, n) = dashboard_metrics(cfg);
    let extra = n.saturating_sub(2);
    let rows = extra.div_ceil(2);
    if cfg.style == PillStyle::Card && cfg.metrics.has(METRIC_NET) && extra > 1 {
        rows as f32 * 18.0
    } else {
        rows.saturating_sub(1) as f32 * 18.0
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
            (cspec.w, cspec.h + dashboard_extra_height(cfg))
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
        PillStyle::Ring => {
            let (w, h) = match cfg.density {
                WidgetDensity::Compact => (180.0, 140.0),
                WidgetDensity::Standard => (PILL_RING_W, PILL_RING_H),
                WidgetDensity::Comfortable => (206.0, 156.0),
            };
            (w, h + dashboard_extra_height(cfg))
        }
    }
}

/// Theme-aware floating-pill dimensions: Fluent/Neutral use their own em-based
/// layouts instead of Paper's fixed widths/heights.
pub fn pill_dimensions_for_theme(
    theme: &Theme,
    cfg: &PillDisplayConfig,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> (f32, f32) {
    let _ = theme;
    #[cfg(feature = "theme-neutral")]
    if theme.style() == ThemeStyle::Neutral {
        return crate::themes::neutral::widgets::pill_dimensions(
            cfg,
            has_gpu_sample,
            has_disk_sample,
        );
    }
    #[cfg(feature = "theme-fluent")]
    if theme.style() == ThemeStyle::Fluent {
        return crate::themes::shared::widgets::pill_dimensions(
            cfg,
            has_gpu_sample,
            has_disk_sample,
        );
    }
    pill_dimensions(cfg, has_gpu_sample, has_disk_sample)
}

/// Theme-aware taskbar-readout dimensions.
pub fn taskbar_dimensions_for_theme(
    theme: &Theme,
    cfg: &TaskbarDisplayConfig,
    has_gpu_sample: bool,
    has_disk_sample: bool,
) -> (f32, f32) {
    let _ = theme;
    #[cfg(feature = "theme-neutral")]
    if theme.style() == ThemeStyle::Neutral {
        return crate::themes::shared::widgets::taskbar_dimensions(cfg, true);
    }
    #[cfg(feature = "theme-fluent")]
    if theme.style() == ThemeStyle::Fluent {
        return crate::themes::shared::widgets::taskbar_dimensions(cfg, false);
    }
    taskbar_dimensions(cfg, has_gpu_sample, has_disk_sample)
}

fn threshold_color_for_bit(
    theme: &Theme,
    bit: velt_core::MetricMask,
    pct: f32,
    normal: D2D1_COLOR_F,
) -> D2D1_COLOR_F {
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

#[derive(Clone, Copy, Default)]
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
    #[cfg(feature = "plus")]
    pub power_watts: Option<f32>,
    #[cfg(feature = "plus")]
    pub fan_rpm: Option<u32>,
    #[cfg(feature = "plus")]
    pub fan_percent: Option<u8>,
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

fn pill_surface(base: &Theme, surface: PillSurface) -> (Theme, D2D1_COLOR_F, f32) {
    if base.high_contrast {
        return (*base, base.panel, 1.0);
    }
    #[cfg(feature = "theme-neutral")]
    if base.style() == ThemeStyle::Neutral {
        return crate::themes::neutral::widgets::surface_theme(base, surface);
    }
    #[cfg(feature = "theme-fluent")]
    if base.style() == ThemeStyle::Fluent {
        return crate::themes::shared::widgets::resolve_theme(base, surface);
    }
    let t = resolve_pill_theme(base, surface);
    (t, t.panel, 1.0)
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
    draw_floating_pill_contents(
        painter,
        base_theme,
        rect,
        cfg,
        metrics,
        disp_cpu,
        disp_mem,
        text_buf,
        hover,
        clean_btn_out,
        true,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_floating_pill_contents(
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
    draw_shell: bool,
) {
    #[cfg(feature = "theme-neutral")]
    if base_theme.style() == crate::themes::ThemeStyle::Neutral {
        crate::themes::neutral::widgets::draw_floating_pill(
            painter,
            base_theme,
            rect,
            cfg,
            metrics,
            disp_cpu,
            disp_mem,
            text_buf,
            hover,
            clean_btn_out,
            draw_shell,
        );
        return;
    }
    #[cfg(feature = "theme-fluent")]
    if base_theme.style() == crate::themes::ThemeStyle::Fluent {
        crate::themes::shared::widgets::draw_floating_pill(
            painter,
            base_theme,
            rect,
            cfg,
            metrics,
            disp_cpu,
            disp_mem,
            text_buf,
            hover,
            clean_btn_out,
            draw_shell,
        );
        return;
    }
    let (t, _, _) = pill_surface(base_theme, cfg.surface);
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
    if draw_shell {
        painter.fill_rounded_rect(card, radius, &panel_bg);
        painter.stroke_rounded_rect(card, radius, 1.0, &t.border_strong);
    }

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
                    #[cfg(feature = "plus")]
                    WidgetMetric::Power => {
                        let txt = fmt_pill_power(
                            text_buf,
                            if cfg.show_labels { "P " } else { "" },
                            metrics.power_watts,
                        );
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
                    #[cfg(feature = "plus")]
                    WidgetMetric::Fan => {
                        let txt = fmt_pill_fan(
                            text_buf,
                            if cfg.show_labels { "F " } else { "" },
                            metrics.fan_rpm,
                            metrics.fan_percent,
                        );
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
                    #[cfg(not(feature = "plus"))]
                    #[allow(unreachable_patterns)]
                    _ => {}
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
                if crate::edition_is_plus() {
                    "Velt+"
                } else {
                    "Velt"
                },
                Rect::new(ox + 45.0, oy + 9.0, 44.0, 18.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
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

            draw_paper_dashboard(painter, &t, rect, cfg, &metrics, cpu, mem, text_buf);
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
                    #[cfg(feature = "plus")]
                    WidgetMetric::Power => {
                        let txt = fmt_pill_power(
                            text_buf,
                            if cfg.show_labels { "P " } else { "" },
                            metrics.power_watts,
                        );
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
                    #[cfg(feature = "plus")]
                    WidgetMetric::Fan => {
                        let txt = fmt_pill_fan(
                            text_buf,
                            if cfg.show_labels { "F " } else { "" },
                            metrics.fan_rpm,
                            metrics.fan_percent,
                        );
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
                    #[cfg(not(feature = "plus"))]
                    #[allow(unreachable_patterns)]
                    _ => {}
                }
                x += mw;
                first = false;
            }
            if cfg.show_bars && cfg.metrics.has(METRIC_CPU | METRIC_MEM) {
                let bar_w = (w - 12.0).max(4.0);
                let cpu_w = metrics
                    .cpu_pct
                    .filter(|_| cfg.metrics.has(METRIC_CPU))
                    .map_or(0.0, |_| (bar_w * (disp_cpu / 100.0)).max(2.0));
                let mem_w = if cfg.metrics.has(METRIC_MEM) {
                    (bar_w * (disp_mem / 100.0)).min(bar_w - cpu_w).max(0.0)
                } else {
                    0.0
                };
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

            draw_paper_dashboard(painter, &t, rect, cfg, &metrics, cpu, mem, text_buf);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_paper_dashboard(
    p: &Painter,
    t: &Theme,
    rect: Rect,
    cfg: &PillDisplayConfig,
    metrics: &PillMetrics,
    cpu: u8,
    mem: u8,
    buf: &mut String,
) {
    let (keys, count) = dashboard_metrics(cfg);
    let ring = cfg.style == PillStyle::Ring;
    let spec = card_layout_spec(cfg.density);
    let left = rect.x + 10.0;
    let width = rect.w - 20.0;
    let net = cfg.metrics.has(METRIC_NET);
    let primary = count.min(2);
    let pod_w = if primary == 2 {
        (width - 8.0) * 0.5
    } else {
        width
    };
    let footer_y = rect.y + if ring { 94.0 } else { spec.foot_y };
    for (i, metric) in keys[..primary].iter().enumerate() {
        let bit = metric.bit();
        let Some((label, txt, pct)) = scalar_readout(bit, cpu, mem, metrics, buf) else {
            continue;
        };
        let label = if bit == METRIC_MEM {
            velt_core::i18n::strings().ui_pill.mem_short
        } else {
            label
        };
        let pod = Rect::new(
            left + i as f32 * (pod_w + 8.0),
            rect.y + spec.pod_y,
            pod_w,
            spec.pod_h,
        );
        let cx = pod.x + pod.w * 0.5;
        let color = match metric {
            WidgetMetric::Cpu => t.metric_color(MetricKind::Cpu),
            WidgetMetric::Memory => t.metric_color(MetricKind::Memory),
            WidgetMetric::Gpu => t.metric_color(MetricKind::Gpu),
            WidgetMetric::Npu => t.metric_color(MetricKind::Npu),
            _ => t.accent,
        };
        let percentage = matches!(
            metric,
            WidgetMetric::Cpu
                | WidgetMetric::Memory
                | WidgetMetric::Gpu
                | WidgetMetric::Npu
                | WidgetMetric::Disk
        );
        if ring {
            let cy = rect.y + 62.0;
            if percentage {
                p.draw_arc_gauge(cx, cy, 26.0, 3.2, pct, t.track, color);
            } else {
                p.fill_circle(cx, cy, 26.0, &t.subtle);
            }
            p.draw_text(
                txt,
                Rect::new(
                    cx - 24.0,
                    cy - if cfg.show_labels { 13.0 } else { 9.0 },
                    48.0,
                    18.0,
                ),
                FontStyle::BodyMedium,
                TextAlign::Center,
                &t.text_1,
            );
            if cfg.show_labels {
                p.draw_text(
                    label,
                    Rect::new(cx - 24.0, cy + 4.0, 48.0, 14.0),
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_3,
                );
            }
        } else {
            p.fill_rounded_rect(pod, 9.0, &t.subtle);
            p.stroke_rounded_rect(pod, 9.0, 1.0, &t.border);
            if cfg.show_labels {
                p.draw_text(
                    label,
                    Rect::new(pod.x + 9.0, pod.y + 5.0, pod.w - 68.0, 18.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
            }
            p.draw_text(
                txt,
                Rect::new(pod.x + 9.0, pod.y + 4.0, pod.w - 18.0, 20.0),
                FontStyle::BodyMedium,
                if cfg.show_labels {
                    TextAlign::Right
                } else {
                    TextAlign::Center
                },
                &t.text_1,
            );
            if bit == METRIC_MEM {
                buf.clear();
                crate::write_mem_unit(buf, metrics.mem_used_bytes, cfg.byte_unit);
                p.draw_text(
                    buf,
                    Rect::new(pod.x + 9.0, pod.y + pod.h - 23.0, pod.w - 40.0, 16.0),
                    FontStyle::SmallMono,
                    TextAlign::Left,
                    &t.text_3,
                );
                if cfg.show_bars {
                    p.draw_ring_progress(
                        pod.x + pod.w - 19.0,
                        pod.y + pod.h - 16.0,
                        9.0,
                        2.6,
                        pct,
                        t.track,
                        color,
                    );
                }
            } else if cfg.show_bars && bit == METRIC_CPU && metrics.cpu_pct.is_some() {
                p.draw_sparkline(
                    Rect::new(pod.x + 10.0, pod.y + pod.h - 24.0, pod.w - 20.0, 17.0),
                    &metrics.cpu_spark,
                    100.0,
                    1.6,
                    color,
                );
            } else if cfg.show_bars && percentage {
                crate::components::widgets::draw_progress_bar(
                    p,
                    t,
                    Rect::new(pod.x + 10.0, pod.y + pod.h - 16.0, pod.w - 20.0, 4.0),
                    pct,
                    color,
                    2.0,
                    0.0,
                );
            }
        }
    }
    let extra = &keys[primary..count];
    if count > 0 && (!extra.is_empty() || net) {
        p.draw_line(left, footer_y, left + width, footer_y, 1.0, &t.border);
    }
    let inline_net = !ring && net && extra.len() == 1;
    let start_y = if ring {
        footer_y + 3.0
    } else {
        rect.y + spec.foot_text_y
    };
    for (i, metric) in extra.iter().enumerate() {
        let Some((label, txt, _)) = scalar_readout(metric.bit(), cpu, mem, metrics, buf) else {
            continue;
        };
        let x = if inline_net {
            left + width - 78.0
        } else {
            left + (i % 2) as f32 * (width + 6.0) * 0.5
        };
        let w = if inline_net {
            78.0
        } else if extra.len() == 1 {
            width
        } else {
            (width - 6.0) * 0.5
        };
        let y = start_y + (i / 2) as f32 * 18.0;
        if cfg.show_labels {
            p.draw_text(
                label,
                Rect::new(x, y, 36.0, spec.foot_text_h),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        }
        p.draw_text(
            txt,
            Rect::new(x, y, w, spec.foot_text_h),
            FontStyle::SmallMono,
            TextAlign::Right,
            &t.text_1,
        );
    }
    if net {
        let ((a, b), (c, d)) = net_pair_order(cfg.net_speed_order, metrics.rx_bps, metrics.tx_bps);
        let txt = crate::format_text(
            buf,
            format_args!(
                "{a}{}  {c}{}",
                PillRate(b, cfg.byte_unit),
                PillRate(d, cfg.byte_unit)
            ),
        );
        let y = if count == 0 {
            rect.y + rect.h * 0.5 - 4.0
        } else if ring {
            rect.y + rect.h - 23.0
        } else {
            start_y + dashboard_extra_height(cfg)
        };
        p.draw_text(
            txt,
            Rect::new(
                left,
                y,
                if inline_net { width - 84.0 } else { width },
                spec.foot_text_h,
            ),
            FontStyle::SmallMono,
            if inline_net {
                TextAlign::Left
            } else {
                TextAlign::Center
            },
            &t.text_2,
        );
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
    taskbar_layout: TaskbarLayoutCache,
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
            taskbar_layout: TaskbarLayoutCache::default(),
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
        self.paint_floating(hwnd, cfg, metrics, None);
    }

    pub fn paint_floating(
        &mut self,
        hwnd: HWND,
        cfg: &PillDisplayConfig,
        metrics: PillMetrics,
        motion: Option<(PillTransition, PillAnchor, std::time::Instant)>,
    ) {
        self.painter.set_language(velt_core::i18n::current_lang());
        let (disp_cpu, disp_mem, cpu, mem) = self.smooth_metrics(metrics.cpu_pct, metrics.mem_pct);
        self.pulse_phase = (self.pulse_phase + 0.22) % std::f32::consts::TAU;
        let (_, mut clear, _) = pill_surface(&self.theme, cfg.surface);
        clear.a = 1.0;
        if self.painter.begin(hwnd, clear).is_err() {
            return;
        }
        let (w, h) = self.painter.viewport_dip();
        self.width = w;
        self.height = h;
        self.clean_btn_rect = None;
        let rect = Rect::new(0.0, 0.0, w, h);
        let ideal = pill_dimensions_for_theme(
            &self.theme,
            cfg,
            metrics.gpu_pct.is_some(),
            metrics.disk_pct.is_some(),
        );
        if let Some((transition, anchor, now)) = motion {
            transition.paint(
                &self.painter,
                now,
                (w, h),
                anchor,
                metrics,
                disp_cpu,
                disp_mem,
                &mut self.text_buf,
            );
        } else if self.theme.style() == ThemeStyle::Paper
            && (w + 0.5 < ideal.0 || h + 0.5 < ideal.1)
        {
            let t = resolve_pill_theme(&self.theme, cfg.surface);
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
        } else {
            motion::paint_native_pill_shell(&self.painter, rect, self.theme, *cfg);
            draw_floating_pill_contents(
                &self.painter,
                &self.theme,
                rect,
                cfg,
                metrics,
                disp_cpu,
                disp_mem,
                &mut self.text_buf,
                self.hover,
                Some(&mut self.clean_btn_rect),
                false,
            );
        }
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
    draw_taskbar_stack_text(
        painter,
        t,
        Rect::new(x, oy, spec.stack_w, h),
        show_labels,
        label,
        pct,
        col,
    );
}

fn draw_taskbar_stack_text(
    painter: &Painter,
    t: &Theme,
    r: Rect,
    show_labels: bool,
    label: &str,
    pct: &str,
    col: D2D1_COLOR_F,
) {
    let Rect { x, y: oy, w, h } = r;
    if show_labels {
        let row_h = ((h - 4.0) * 0.5).max(12.0);
        let sy = oy + (h - row_h * 2.0) * 0.5;
        painter.draw_text(
            label,
            Rect::new(x, sy, w, row_h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        painter.draw_text(
            pct,
            Rect::new(x, sy + row_h, w, row_h),
            FontStyle::Mono,
            TextAlign::Left,
            &col,
        );
    } else {
        painter.draw_text(
            pct,
            Rect::new(x, oy, w, h),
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
    bit: velt_core::MetricMask,
    cpu: u8,
    mem: u8,
    metrics: PillMetrics,
    text_buf: &mut String,
) {
    let Some((label, txt, pct)) = scalar_readout(bit, cpu, mem, &metrics, text_buf) else {
        return;
    };
    let col = threshold_color_for_bit(t, bit, pct, t.text_1);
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

fn draw_taskbar_tray_badge(
    painter: &Painter,
    t: &Theme,
    x: f32,
    oy: f32,
    h: f32,
    metrics: &PillMetrics,
) {
    let badge = Rect::new(
        x,
        oy + (h - TASKBAR_TRAY_BADGE_W) * 0.5,
        TASKBAR_TRAY_BADGE_W,
        TASKBAR_TRAY_BADGE_W,
    );
    painter.fill_rounded_rect(badge, TASKBAR_TRAY_BADGE_W * 0.5, &t.subtle);
    painter.stroke_rounded_rect(badge, TASKBAR_TRAY_BADGE_W * 0.5, 1.0, &t.border);
    let cx = badge.x + badge.w * 0.5;
    let cy = badge.y + badge.h * 0.5;
    painter.draw_arc_gauge(
        cx,
        cy,
        8.0,
        2.0,
        metrics.mem_pct.clamp(0.0, 100.0),
        t.track,
        t.metric_color(MetricKind::Memory),
    );
    if let Some(cpu) = metrics.cpu_pct {
        let heights = [metrics.cpu_spark[12], metrics.cpu_spark[14], cpu];
        for (i, load) in heights.into_iter().enumerate() {
            let bar_h = 1.5 + load.clamp(0.0, 100.0) * 0.075;
            painter.fill_rounded_rect(
                Rect::new(cx - 4.0 + 3.0 * i as f32, cy + 4.0 - bar_h, 2.0, bar_h),
                1.0,
                &t.text_1,
            );
        }
    } else {
        painter.draw_line(cx - 3.0, cy, cx + 3.0, cy, 1.5, &t.text_3);
    }
}

/// Keep the readout and its optional trailing preview in disjoint slots.
pub(crate) fn reserve_taskbar_preview(
    p: &Painter,
    t: &Theme,
    mut r: Rect,
    cfg: &TaskbarDisplayConfig,
    metrics: &PillMetrics,
    motion: Option<TaskbarReadoutMotion>,
) -> Rect {
    if !cfg.show_tray_preview {
        return r;
    }
    let _chrome = motion.and_then(|m| m.chrome(p, r));
    if cfg.vertical && r.h >= TASKBAR_PREVIEW_SPACE + 44.0 && r.w >= 22.0 {
        r.h -= TASKBAR_PREVIEW_SPACE;
        draw_taskbar_tray_badge(
            p,
            t,
            r.x + (r.w - TASKBAR_TRAY_BADGE_W) * 0.5,
            r.y + r.h,
            TASKBAR_PREVIEW_SPACE,
            metrics,
        );
    } else if !cfg.vertical && r.w >= TASKBAR_PREVIEW_SPACE + 64.0 && r.h >= 22.0 {
        r.w -= TASKBAR_PREVIEW_SPACE;
        draw_taskbar_tray_badge(p, t, r.x + r.w + 4.0, r.y, r.h, metrics);
    }
    r
}

fn draw_paper_taskbar_shell(
    painter: &Painter,
    rect: Rect,
    cfg: &TaskbarDisplayConfig,
    t: &Theme,
    hovered: bool,
) {
    let hover_bg = if cfg.dark_taskbar {
        D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.06,
        }
    } else {
        D2D1_COLOR_F {
            a: 0.035,
            ..Default::default()
        }
    };
    let capsule = Rect::new(
        rect.x + 0.5,
        rect.y + 0.5,
        (rect.w - 1.0).max(1.0),
        (rect.h - 1.0).max(1.0),
    );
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
    draw_taskbar_contents(
        painter, base_theme, rect, cfg, metrics, disp_cpu, disp_mem, text_buf, hovered, true, None,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_taskbar_contents(
    painter: &Painter,
    base_theme: &Theme,
    rect: Rect,
    cfg: &TaskbarDisplayConfig,
    metrics: PillMetrics,
    disp_cpu: f32,
    disp_mem: f32,
    text_buf: &mut String,
    hovered: bool,
    draw_shell: bool,
    motion: Option<TaskbarReadoutMotion>,
) {
    #[cfg(feature = "theme-neutral")]
    if base_theme.style() == crate::themes::ThemeStyle::Neutral {
        crate::themes::neutral::widgets::draw_taskbar_widget(
            painter, base_theme, rect, cfg, metrics, disp_cpu, disp_mem, text_buf, hovered, motion,
        );
        return;
    }
    #[cfg(feature = "theme-fluent")]
    if base_theme.style() == crate::themes::ThemeStyle::Fluent {
        crate::themes::shared::widgets::draw_taskbar_widget(
            painter, base_theme, rect, cfg, metrics, disp_cpu, disp_mem, text_buf, hovered, motion,
        );
        return;
    }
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

    let spec = taskbar_spec(cfg.density, cfg.show_labels, cfg.font_scale_pct);
    if draw_shell {
        let _chrome = motion.and_then(|m| m.chrome(painter, rect));
        draw_paper_taskbar_shell(painter, rect, cfg, &t, hovered);
    }

    if cfg.vertical {
        let rect = reserve_taskbar_preview(painter, &t, rect, cfg, &metrics, motion);
        let h = rect.h;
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
            if !taskbar_metric_visible(
                metric,
                metrics.gpu_pct.is_some(),
                metrics.disk_pct.is_some(),
            ) {
                continue;
            }
            if drawn > 0 {
                let _chrome = motion.and_then(|m| m.chrome(painter, rect));
                painter.draw_line(
                    ox + 8.0,
                    y - vspec.gap * 0.5,
                    ox + w - 8.0,
                    y - vspec.gap * 0.5,
                    1.0,
                    &t.border,
                );
            }
            let height = if bit == METRIC_NET {
                vspec.net_h
            } else if cfg.show_labels {
                vspec.scalar_label_h
            } else {
                vspec.scalar_nolabel_h
            };
            let _metric = motion.map(|m| m.draw(painter, drawn, Rect::new(ox, y, w, height)));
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
            } else if let Some((label, txt, pct)) =
                scalar_readout(bit, cpu, mem, &metrics, text_buf)
            {
                let col = threshold_color_for_bit(&t, bit, pct, t.text_1);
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
        let _chrome = motion.and_then(|m| m.chrome(painter, rect));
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
            {
                let _chrome = motion.and_then(|m| m.chrome(painter, badge_r));
                painter.fill_rounded_rect(badge_r, TASKBAR_BRAND_BADGE_W * 0.5, &t.subtle);
                draw_velt_four_bars(painter, badge_r.x + 4.2, badge_r.y + 9.0, &t.text_1);
            }

            let (segs, count) = taskbar_compact_segments_ordered(
                cfg.metrics,
                cfg.metric_order,
                metrics.gpu_pct.is_some(),
                metrics.disk_pct.is_some(),
            );
            if count == 0 {
                painter.draw_text(
                    if crate::edition_is_plus() {
                        "Velt+"
                    } else {
                        "Velt"
                    },
                    Rect::new(badge_r.x + badge_r.w + 6.0, oy, 40.0, h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );
                if cfg.show_tray_preview {
                    let sx = ox + 68.0;
                    draw_sep(sx);
                    draw_taskbar_tray_badge(painter, &t, sx + spec.sep_w, oy, h, &metrics);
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
                let _metric = motion
                    .map(|m| m.draw(painter, idx, Rect::new(x, oy, seg.width_with_spec(spec), h)));
                match seg {
                    #[cfg(feature = "plus")]
                    TaskbarSegmentKind::Sensor(metric) => {
                        if let Some((label, txt, _)) =
                            scalar_readout(metric.bit(), cpu, mem, &metrics, text_buf)
                        {
                            draw_taskbar_stack_text(
                                painter,
                                &t,
                                Rect::new(x, oy, spec.stack_w, h),
                                cfg.show_labels,
                                label,
                                txt,
                                t.text_1,
                            );
                        }
                    }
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
                draw_taskbar_tray_badge(painter, &t, x + spec.sep_w, oy, h, &metrics);
            }
        }
        TaskbarLayoutMode::DualRow => {
            {
                let _chrome = motion.and_then(|m| m.chrome(painter, rect));
                draw_velt_four_bars(painter, ox + 9.0, oy + h * 0.5, &t.text_1);
            }

            let (cols, count) = taskbar_columns_ordered(
                cfg.metrics,
                cfg.metric_order,
                metrics.gpu_pct.is_some(),
                metrics.disk_pct.is_some(),
            );
            if count == 0 {
                painter.draw_text(
                    if crate::edition_is_plus() {
                        "Velt+"
                    } else {
                        "Velt"
                    },
                    Rect::new(ox + 26.0, oy, 44.0, h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );
                if cfg.show_tray_preview {
                    let sx = ox + 68.0;
                    draw_sep(sx);
                    draw_taskbar_tray_badge(painter, &t, sx + spec.sep_w, oy, h, &metrics);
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
            let mut readout = 0;
            for (idx, col) in cols.into_iter().take(count).flatten().enumerate() {
                if idx > 0 {
                    draw_sep(x);
                    x += spec.sep_w;
                }
                let cw = match col {
                    TaskbarColumn::Pair(_, _) => spec.pair_w,
                    TaskbarColumn::Net => spec.net_w,
                };
                let mut row_guard = |slot| {
                    let i = readout;
                    readout += 1;
                    motion.map(|m| m.draw(painter, i, slot))
                };
                match col {
                    TaskbarColumn::Pair(top_bit, bot_bit) => {
                        if let Some(bot) = bot_bit {
                            let top = Rect::new(x, top_y, cw, row_h);
                            let metric = row_guard(top);
                            draw_taskbar_dual_scalar(
                                painter,
                                &t,
                                top,
                                spec,
                                cfg.show_labels,
                                top_bit,
                                cpu,
                                mem,
                                metrics,
                                text_buf,
                            );
                            drop(metric);
                            let bottom = Rect::new(x, bot_y, cw, row_h);
                            let _metric = row_guard(bottom);
                            draw_taskbar_dual_scalar(
                                painter,
                                &t,
                                bottom,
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
                            let row = Rect::new(x, oy + (h - single_h) * 0.5, cw, single_h);
                            let _metric = row_guard(row);
                            draw_taskbar_dual_scalar(
                                painter,
                                &t,
                                row,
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
                    TaskbarColumn::Net => {
                        let _metric = row_guard(Rect::new(x, oy, cw, h));
                        draw_taskbar_net_block(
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
                        );
                    }
                }
                x += cw;
            }
            if cfg.show_tray_preview {
                draw_sep(x);
                draw_taskbar_tray_badge(painter, &t, x + spec.sep_w, oy, h, &metrics);
            }
        }
        TaskbarLayoutMode::SplitDual => {
            let badge_r = Rect::new(
                ox + TASKBAR_PAD_LEFT,
                oy + (h - TASKBAR_BRAND_BADGE_W) * 0.5,
                TASKBAR_BRAND_BADGE_W,
                TASKBAR_BRAND_BADGE_W,
            );
            {
                let _chrome = motion.and_then(|m| m.chrome(painter, badge_r));
                painter.fill_rounded_rect(badge_r, TASKBAR_BRAND_BADGE_W * 0.5, &t.subtle);
                draw_velt_four_bars(painter, badge_r.x + 4.2, badge_r.y + 9.0, &t.text_1);
            }

            let (segs, count) = taskbar_compact_segments_ordered(
                cfg.metrics,
                cfg.metric_order,
                metrics.gpu_pct.is_some(),
                metrics.disk_pct.is_some(),
            );
            if count == 0 {
                painter.draw_text(
                    if crate::edition_is_plus() {
                        "Velt+"
                    } else {
                        "Velt"
                    },
                    Rect::new(badge_r.x + badge_r.w + 6.0, oy, 40.0, h),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );
                if cfg.show_tray_preview {
                    let sx = ox + 68.0;
                    draw_sep(sx);
                    draw_taskbar_tray_badge(painter, &t, sx + spec.sep_w, oy, h, &metrics);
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
            for (idx, seg) in segs.into_iter().take(count).flatten().enumerate() {
                let is_net = seg == TaskbarSegmentKind::Net;
                if let Some(prev) = prev_is_net {
                    if prev || is_net {
                        x += TASKBAR_SPLIT_GAP;
                    } else {
                        draw_sep(x);
                        x += spec.sep_w;
                    }
                }
                let sw = seg.width_with_spec(spec)
                    + if is_net {
                        TASKBAR_SPLIT_POD_PAD_X * 2.0
                    } else {
                        0.0
                    };
                let _metric = motion.map(|m| m.draw(painter, idx, Rect::new(x, oy, sw, h)));
                match seg {
                    #[cfg(feature = "plus")]
                    TaskbarSegmentKind::Sensor(metric) => {
                        if let Some((label, txt, _)) =
                            scalar_readout(metric.bit(), cpu, mem, &metrics, text_buf)
                        {
                            draw_taskbar_stack_text(
                                painter,
                                &t,
                                Rect::new(x, oy, spec.stack_w, h),
                                cfg.show_labels,
                                label,
                                txt,
                                t.text_1,
                            );
                        }
                        x += seg.width_with_spec(spec);
                    }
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
                draw_taskbar_tray_badge(painter, &t, x, oy, h, &metrics);
            }
        }
    }
}

fn taskbar_config_for_height(cfg: &TaskbarDisplayConfig, h: f32) -> TaskbarDisplayConfig {
    let layout_mode = if !cfg.vertical && h + 0.5 < 28.0 {
        TaskbarLayoutMode::CompactSingle
    } else {
        taskbar_effective_layout_mode(cfg, h)
    };
    TaskbarDisplayConfig {
        layout_mode,
        ..*cfg
    }
}

/// One native layout for steady painting, transitions and skeleton slot capture.
#[allow(clippy::too_many_arguments)]
fn draw_native_taskbar_face(
    p: &Painter,
    face: TaskbarFace,
    rect: Rect,
    cfg: &TaskbarDisplayConfig,
    metrics: PillMetrics,
    cpu: f32,
    mem: f32,
    text: &mut String,
    hovered: bool,
    motion: Option<TaskbarReadoutMotion>,
) {
    let cfg = taskbar_config_for_height(
        &TaskbarDisplayConfig {
            dark_taskbar: face.dark,
            ..*cfg
        },
        rect.h,
    );
    if !taskbar_should_use_constrained(
        face.theme,
        &cfg,
        metrics.gpu_pct.is_some(),
        metrics.disk_pct.is_some(),
        rect.w,
        rect.h,
    ) {
        draw_taskbar_contents(
            p,
            &face.theme,
            rect,
            &cfg,
            metrics,
            cpu,
            mem,
            text,
            hovered,
            true,
            motion,
        );
        return;
    }
    let mode = if face.dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    let t = Theme::for_theme(
        face.theme.id,
        mode,
        face.theme.accent_color,
        face.theme.custom_accent_hex,
    );
    if face.theme.style() == ThemeStyle::Paper {
        let _chrome = motion.and_then(|m| m.chrome(p, rect));
        draw_paper_taskbar_shell(p, rect, &cfg, &t, hovered);
    }
    let rect = reserve_taskbar_preview(p, &t, rect, &cfg, &metrics, motion);
    draw_constrained_readouts(
        p,
        text,
        rect,
        cfg.metrics,
        cfg.metric_order,
        cfg.net_speed_order,
        cfg.show_labels,
        cfg.byte_unit,
        cfg.vertical,
        cfg!(feature = "plus"),
        metrics,
        cpu.round().clamp(0.0, 100.0) as u8,
        mem.round().clamp(0.0, 100.0) as u8,
        t.text_1,
        motion,
    );
}

impl FloatingPillView {
    /// Request a new paint after EndPaint validates the failed frame.
    pub fn take_retry_paint(&self) -> bool {
        self.painter.take_retry_paint()
    }

    /// The native window stays inside the Explorer dock plan throughout the motion.
    pub fn paint_taskbar(&mut self, hwnd: HWND, cfg: &TaskbarDisplayConfig, metrics: PillMetrics) {
        let _ = self.paint_taskbar_with_motion(hwnd, cfg, metrics, None);
    }

    pub fn paint_taskbar_with_motion(
        &mut self,
        hwnd: HWND,
        cfg: &TaskbarDisplayConfig,
        metrics: PillMetrics,
        motion: Option<(TaskbarTransition, std::time::Instant)>,
    ) -> Option<TaskbarFrame> {
        self.painter.set_language(velt_core::i18n::current_lang());
        self.painter.set_widget_font_scale(cfg.font_scale_pct);
        let (disp_cpu, disp_mem, _, _) = self.smooth_metrics(metrics.cpu_pct, metrics.mem_pct);
        let bg = motion.map_or_else(
            || taskbar_clear_color(cfg.dark_taskbar),
            |(tr, now)| tr.clear_color(now),
        );
        self.painter.begin(hwnd, bg).ok()?;
        let (w, h) = self.painter.viewport_dip();
        self.width = w;
        self.height = h;
        self.clean_btn_rect = None;
        let rect = Rect::new(0.0, 0.0, w, h);
        if let Some((tr, now)) = motion {
            let frame = tr.paint(
                &self.painter,
                now,
                rect,
                cfg,
                metrics,
                disp_cpu,
                disp_mem,
                &mut self.text_buf,
                &mut self.taskbar_layout,
            );
            self.painter.end();
            Some(frame)
        } else {
            draw_native_taskbar_face(
                &self.painter,
                TaskbarFace {
                    theme: self.theme,
                    dark: cfg.dark_taskbar,
                },
                rect,
                cfg,
                metrics,
                disp_cpu,
                disp_mem,
                &mut self.text_buf,
                self.hover.is_some(),
                None,
            );
            self.painter.end();
            None
        }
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
        draw_constrained_readouts(
            &self.painter,
            &mut self.text_buf,
            Rect::new(0.0, 0.0, self.width, self.height),
            enabled_metrics,
            metric_order,
            net_speed_order,
            show_labels,
            byte_unit,
            vertical,
            allow_extended_metrics,
            metrics,
            cpu,
            mem,
            text_color,
            None,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_constrained_readouts(
    painter: &Painter,
    text_buf: &mut String,
    rect: Rect,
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
    motion: Option<TaskbarReadoutMotion>,
) {
    let mut active = [WidgetMetric::Cpu; velt_core::WIDGET_METRIC_COUNT];
    let mut count = 0usize;
    for &m in metric_order.as_slice() {
        let on = match m {
            WidgetMetric::Cpu => enabled_metrics.has(METRIC_CPU),
            WidgetMetric::Memory => enabled_metrics.has(METRIC_MEM),
            WidgetMetric::Network => enabled_metrics.has(METRIC_NET),
            WidgetMetric::Gpu => enabled_metrics.has(METRIC_GPU) && metrics.gpu_pct.is_some(),
            WidgetMetric::Disk => enabled_metrics.has(METRIC_DISK) && metrics.disk_pct.is_some(),
            WidgetMetric::Npu => {
                allow_extended_metrics
                    && enabled_metrics.has(velt_core::METRIC_NPU)
                    && metrics.npu_pct.is_some()
            }
            WidgetMetric::Temperature => allow_extended_metrics && enabled_metrics.has(METRIC_TEMP),
            #[cfg(feature = "plus")]
            WidgetMetric::Power => {
                allow_extended_metrics && enabled_metrics.has(velt_core::METRIC_POWER)
            }
            #[cfg(feature = "plus")]
            WidgetMetric::Fan => {
                allow_extended_metrics && enabled_metrics.has(velt_core::METRIC_FAN)
            }
            #[cfg(not(feature = "plus"))]
            #[allow(unreachable_patterns)]
            _ => false,
        };
        if on && count < active.len() {
            active[count] = m;
            count += 1;
        }
    }
    if count == 0 {
        return;
    }
    let line_h = (14.5 * painter.font_scale()).max(12.0);
    let net_index = active[..count]
        .iter()
        .position(|m| *m == WidgetMetric::Network);
    // Give the two network rates their own line in narrow slots rather than
    // shrinking them into the same tiny cell as a three-character percentage.
    let net_row = !vertical
        && net_index.is_some()
        && count >= 3
        && rect.h >= 26.0
        && rect.w < count as f32 * 52.0;
    let stacked_net =
        vertical && net_index.is_some() && rect.h - 4.0 >= (count + 1) as f32 * line_h;
    let rows = if vertical {
        count + usize::from(stacked_net)
    } else if net_row || rect.h >= (line_h * 2.0 + 4.0) {
        2.min(count)
    } else {
        1
    };
    let cols = if net_row {
        count - 1
    } else {
        count.div_ceil(rows)
    };
    let content = Rect::new(
        rect.x + 3.0,
        rect.y + 2.0,
        (rect.w - 6.0).max(0.0),
        (rect.h - 4.0).max(0.0),
    );
    let cell_w = content.w / cols as f32;
    let cell_h = content.h / rows as f32;
    let ((first_arrow, first_bps), (second_arrow, second_bps)) =
        net_pair_order(net_speed_order, metrics.rx_bps, metrics.tx_bps);
    let mut next_x = content.x;
    let linear_weight = if rows == 1 && net_index.is_some() {
        count as f32 + 1.4
    } else {
        count as f32
    };
    for (index, &metric) in active[..count].iter().enumerate() {
        if stacked_net && Some(index) == net_index {
            let cell = Rect::new(
                content.x,
                content.y + index as f32 * cell_h,
                content.w,
                2.0 * cell_h,
            );
            let _readout = motion.map(|m| m.draw(painter, index, cell));
            for (line, (arrow, bps)) in [(first_arrow, first_bps), (second_arrow, second_bps)]
                .into_iter()
                .enumerate()
            {
                let label = crate::format_text(
                    text_buf,
                    format_args!("{arrow}{}", PillRate(bps, byte_unit)),
                );
                painter.draw_fitted_text(
                    label,
                    Rect::new(
                        cell.x + 2.0,
                        cell.y + line as f32 * cell_h,
                        (cell.w - 4.0).max(0.0),
                        cell_h,
                    ),
                    text_color,
                );
            }
            continue;
        }
        let text = match metric {
            WidgetMetric::Cpu => fmt_pill_pct(
                text_buf,
                if show_labels { "C " } else { "" },
                metrics.cpu_pct.map(|_| cpu),
                false,
            ),
            WidgetMetric::Memory => {
                fmt_pill_pct(text_buf, if show_labels { "M " } else { "" }, mem, false)
            }
            WidgetMetric::Network => crate::format_text(
                text_buf,
                format_args!(
                    "{first_arrow}{} {second_arrow}{}",
                    PillRate(first_bps, byte_unit),
                    PillRate(second_bps, byte_unit)
                ),
            ),
            WidgetMetric::Gpu => crate::format_text(
                text_buf,
                format_args!(
                    "{}{:.0}%",
                    if show_labels { "G " } else { "" },
                    Fixed::new(metrics.gpu_pct.unwrap_or(0.0).clamp(0.0, 100.0))
                ),
            ),
            WidgetMetric::Npu => crate::format_text(
                text_buf,
                format_args!(
                    "{}{:.0}%",
                    if show_labels { "N " } else { "" },
                    Fixed::new(metrics.npu_pct.unwrap_or(0.0).clamp(0.0, 100.0))
                ),
            ),
            WidgetMetric::Temperature => fmt_pill_temp(text_buf, "", metrics.temp_celsius, "°C"),
            #[cfg(feature = "plus")]
            WidgetMetric::Power => fmt_pill_power(text_buf, "", metrics.power_watts),
            #[cfg(feature = "plus")]
            WidgetMetric::Fan => fmt_pill_fan(text_buf, "", metrics.fan_rpm, metrics.fan_percent),
            WidgetMetric::Disk => crate::format_text(
                text_buf,
                format_args!(
                    "{}{:.0}%",
                    if show_labels { "D " } else { "" },
                    Fixed::new(metrics.disk_pct.unwrap_or(0.0).clamp(0.0, 100.0))
                ),
            ),
            #[cfg(not(feature = "plus"))]
            #[allow(unreachable_patterns)]
            _ => "",
        };
        let cell = if net_row {
            let net_index = net_index.expect("net row has a network readout");
            if index == net_index {
                Rect::new(content.x, content.y + cell_h, content.w, cell_h)
            } else {
                let col = index - usize::from(index > net_index);
                Rect::new(content.x + col as f32 * cell_w, content.y, cell_w, cell_h)
            }
        } else if rows == 1 {
            let weight = if metric == WidgetMetric::Network {
                2.4
            } else {
                1.0
            };
            let w = content.w * weight / linear_weight;
            let cell = Rect::new(next_x, content.y, w, cell_h);
            next_x += w;
            cell
        } else {
            let row =
                index / cols + usize::from(stacked_net && net_index.is_some_and(|n| index > n));
            Rect::new(
                content.x + (index % cols) as f32 * cell_w,
                content.y + row as f32 * cell_h,
                cell_w,
                cell_h,
            )
        };
        let gap = (cell.w * 0.10).min(4.0);
        let cell = Rect::new(cell.x + gap * 0.5, cell.y, cell.w - gap, cell.h);
        let _readout = motion.map(|m| m.draw(painter, index, cell));
        painter.draw_fitted_text(text, cell, text_color);
    }
}

fn scalar_readout<'a>(
    bit: velt_core::MetricMask,
    cpu: u8,
    mem: u8,
    metrics: &PillMetrics,
    buf: &'a mut String,
) -> Option<(&'static str, &'a str, f32)> {
    let (label, value) = match bit {
        METRIC_CPU => ("CPU", metrics.cpu_pct.map(|_| cpu as f32)),
        METRIC_MEM => ("MEM", Some(mem as f32)),
        METRIC_GPU => ("GPU", metrics.gpu_pct),
        METRIC_DISK => ("DSK", metrics.disk_pct),
        velt_core::METRIC_NPU => ("NPU", metrics.npu_pct),
        METRIC_TEMP => {
            return Some((
                "TEMP",
                fmt_pill_temp(buf, "", metrics.temp_celsius, "°C"),
                metrics.temp_celsius.unwrap_or_default() as f32,
            ));
        }
        #[cfg(feature = "plus")]
        velt_core::METRIC_POWER => {
            return Some(("PWR", fmt_pill_power(buf, "", metrics.power_watts), 0.0));
        }
        #[cfg(feature = "plus")]
        velt_core::METRIC_FAN => {
            return Some((
                "FAN",
                fmt_pill_fan(buf, "", metrics.fan_rpm, metrics.fan_percent),
                metrics.fan_percent.unwrap_or_default() as f32,
            ));
        }
        _ => return None,
    };
    let pct = value.map(|v| v.clamp(0.0, 100.0));
    Some((
        label,
        fmt_pill_pct(buf, "", pct.map(|v| v.round() as u8), false),
        pct.unwrap_or_default(),
    ))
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

#[cfg(test)]
#[path = "pill_tests.rs"]
mod tests;
