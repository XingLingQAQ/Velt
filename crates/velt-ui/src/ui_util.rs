//! Pure formatting, layout and numeric helpers shared across Velt UI modules.
//!
//! This module deliberately has no dependency on `VeltUi`, `AppState` or any
//! action enum so layout/format behavior can be unit-tested and reused freely.

use std::fmt::{self, Write};

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[cfg(test)]
use crate::painter::Rect;
use velt_core::{ByteUnit, Fixed};
pub(crate) fn step_toward(val: &mut f32, target: f32, factor: f32) -> bool {
    if (*val - target).abs() <= 0.005 {
        *val = target;
        false
    } else {
        *val += (target - *val) * factor;
        true
    }
}

pub(crate) fn step_toward_px(val: &mut f32, target: f32, factor: f32) -> bool {
    if (*val - target).abs() <= 0.15 {
        *val = target;
        false
    } else {
        *val += (target - *val) * factor;
        true
    }
}

pub(crate) fn fade_color(mut c: D2D1_COLOR_F, alpha: f32) -> D2D1_COLOR_F {
    c.a *= alpha;
    c
}

pub(crate) fn lerp_color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let k = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * k,
        g: a.g + (b.g - a.g) * k,
        b: a.b + (b.b - a.b) * k,
        a: a.a + (b.a - a.a) * k,
    }
}

#[inline(never)]
pub(crate) fn format_text<'a>(buf: &'a mut String, args: fmt::Arguments<'_>) -> &'a str {
    buf.clear();
    let _ = buf.write_fmt(args);
    buf
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct GpuPerfLayout {
    pub(crate) chart_r: Rect,
    pub(crate) engines_r: Rect,
    pub(crate) stats_y: f32,
}

#[cfg(test)]
pub(crate) fn layout_gpu_perf_regions(right_r: Rect, px: f32, pw: f32) -> GpuPerfLayout {
    let chart_y = right_r.y + 78.0;
    let engine_h = 44.0;
    let gap_above_engines = 12.0;
    let gap_below_engines = 14.0;
    let stat_h = 58.0;
    let bottom_pad = 16.0;
    let reserved = 78.0 + gap_above_engines + engine_h + gap_below_engines + stat_h + bottom_pad;
    let chart_h = (right_r.h - reserved).clamp(110.0, 290.0);
    let chart_r = Rect::new(px, chart_y, pw, chart_h);
    let engines_r = Rect::new(px, chart_r.y + chart_r.h + gap_above_engines, pw, engine_h);
    let stats_y = engines_r.y + engines_r.h + gap_below_engines;
    GpuPerfLayout {
        chart_r,
        engines_r,
        stats_y,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NameCellLayout {
    pub(crate) primary_rect_w: f32,
    pub(crate) tag_rect: Option<(f32, f32)>,
    pub(crate) tag_text_rect: Option<(f32, f32)>,
    pub(crate) secondary_rect: Option<(f32, f32)>,
}

pub(crate) fn layout_name_cell_segments(
    label_x: f32,
    label_w: f32,
    primary_w: f32,
    tag_w: Option<f32>,
    secondary_w: Option<f32>,
) -> NameCellLayout {
    let label_w = label_w.max(0.0);
    let reserve_sec = if label_w >= 160.0 {
        secondary_w.map_or(0.0, |sw| sw.max(0.0).ceil().clamp(48.0, 110.0) + 8.0)
    } else {
        0.0
    };
    let primary_budget = (label_w - reserve_sec).max(20.0).min(label_w);
    let primary_rect_w = (primary_w.max(0.0).ceil() + 2.0).min(primary_budget);
    let right_edge = label_x + label_w;
    let mut cursor = label_x + primary_rect_w;

    let mut tag_rect = None;
    let mut tag_text_rect = None;
    if let Some(tw) = tag_w {
        let tag_x = cursor + 6.0;
        let avail = (right_edge - reserve_sec - tag_x).max(0.0);
        if avail > 24.0 {
            let pill_w = (tw.max(0.0).ceil() + 12.0).min(avail);
            tag_rect = Some((tag_x, pill_w));
            let text_w = (pill_w - 10.0).max(0.0);
            if text_w > 4.0 {
                tag_text_rect = Some((tag_x + 5.0, text_w));
            }
            cursor = tag_x + pill_w;
        }
    }

    let secondary_rect = if secondary_w.is_some() {
        let sec_x = cursor + 8.0;
        let sec_w = (right_edge - sec_x).max(0.0);
        (sec_w > 34.0).then_some((sec_x, sec_w))
    } else {
        None
    };

    NameCellLayout {
        primary_rect_w,
        tag_rect,
        tag_text_rect,
        secondary_rect,
    }
}

#[cfg(test)]
pub(crate) fn sidebar_icon_rect(btn: Rect, font_scale: f32) -> Rect {
    let side = (16.0 * font_scale.clamp(0.9, 1.2)).round();
    let x = btn.x + 12.0;
    let y = (btn.y + (btn.h - side) * 0.5).round();
    Rect::new(x, y, side, side)
}

#[cfg(test)]
pub(crate) fn format_mem_into(buf: &mut String, bytes: u64) -> &str {
    format_mem_unit_into(buf, bytes, ByteUnit::Legacy)
}

pub(crate) fn write_mem(buf: &mut String, bytes: u64) {
    write_mem_unit(buf, bytes, ByteUnit::Legacy);
}

pub(crate) fn format_mem_unit_into(buf: &mut String, bytes: u64, unit: ByteUnit) -> &str {
    buf.clear();
    write_mem_unit(buf, bytes, unit);
    buf
}

pub(crate) fn write_mem_unit(buf: &mut String, bytes: u64, unit: ByteUnit) {
    velt_core::write_mem_unit(buf, bytes, unit);
}

pub(crate) fn format_mem_unit(bytes: u64, unit: ByteUnit) -> String {
    let mut buf = String::new();
    format_mem_unit_into(&mut buf, bytes, unit);
    buf
}

pub(crate) fn format_rate_unit_into(buf: &mut String, bps: u64, unit: ByteUnit) -> &str {
    buf.clear();
    write_rate_unit(buf, bps, unit);
    buf
}

pub(crate) fn format_rate_unit(bps: u64, unit: ByteUnit) -> String {
    let mut buf = String::new();
    write_rate_unit(&mut buf, bps, unit);
    buf
}

pub(crate) fn write_rate_unit(buf: &mut String, bps: u64, unit: ByteUnit) {
    velt_core::write_rate_unit(buf, bps, unit);
}

/// Formats a byte-throughput rate expressed in MiB/s (`bytes_per_sec / 1_048_576`)
/// into `MB/s` or `MiB/s` (bytes per second, not bits per second) according to `unit`.
pub(crate) fn format_rate_mbs_into(
    buf: &mut String,
    mb_per_sec_1024: f64,
    unit: ByteUnit,
    decimals: usize,
) -> &str {
    buf.clear();
    let base = unit.base();
    let units = unit.rate_units();
    let val = (mb_per_sec_1024 * 1_048_576.0) / (base * base);
    let _ = write!(buf, "{val:.decimals$} {}", units[2], val = Fixed::new(val));
    buf
}

/// Formats a byte-throughput rate expressed in MiB/s into `MB/s` or `MiB/s`.
pub(crate) fn format_rate_mbs(mb_per_sec_1024: f64, unit: ByteUnit, decimals: usize) -> String {
    let mut buf = String::new();
    format_rate_mbs_into(&mut buf, mb_per_sec_1024, unit, decimals);
    buf
}

pub(crate) fn format_link_speed_into(buf: &mut String, bps: u64) -> &str {
    buf.clear();
    if bps == 0 {
        buf.push('—');
    } else if bps >= 1_000_000_000 {
        let gbps = bps as f64 / 1_000_000_000.0;
        if (gbps - gbps.round()).abs() < 0.05 {
            let _ = write!(buf, "{:.0} Gbps", Fixed::new(gbps.round()));
        } else {
            let _ = write!(buf, "{gbps:.1} Gbps", gbps = Fixed::new(gbps));
        }
    } else if bps >= 1_000_000 {
        let _ = write!(buf, "{:.0} Mbps", Fixed::new(bps as f64 / 1_000_000.0));
    } else {
        let _ = write!(buf, "{:.0} Kbps", Fixed::new(bps as f64 / 1_000.0));
    }
    buf
}

pub(crate) fn format_link_speed(bps: u64) -> String {
    let mut buf = String::new();
    format_link_speed_into(&mut buf, bps);
    buf
}

pub(crate) fn network_chart_max(peak_mb_per_sec: f32) -> f32 {
    (peak_mb_per_sec * 1.2).max(0.5)
}

pub(crate) fn format_uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{days}d {hours:02}h")
    } else {
        format!("{hours:02}h {mins:02}m")
    }
}

pub fn extract_exe_from_cmd(cmd: &str) -> String {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix('"')
        && let Some(end) = rest.find('"')
    {
        return rest[..end].to_owned();
    }
    trimmed
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned()
}
