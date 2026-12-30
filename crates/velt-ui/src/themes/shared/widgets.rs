//! Fluent / WinUI 3 floating-widget (pill) and taskbar-readout faces.
//!
//! Styled after Windows 11 / WinUI 3 Acrylic flyouts and taskbar control plates:
//! layered elevation shadow, subtle top-to-bottom luminance sheen, crisp 1px
//! specular top rim, 3-tier semantic load coloring (normal / warm / danger),
//! stemmed directional arrows, and inset rounded progress indicators.
//! Everything here is drawn with `&Painter` primitives and stack buffers only —
//! zero heap allocation on the hot frame path.
//!
//! Neutral borrows the shared reading/metric label helpers from this module;
//! the Fluent pill/taskbar drawing surface is only built with Fluent enabled.

#![cfg_attr(not(feature = "theme-fluent"), allow(dead_code))]

use std::fmt::Write as _;

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::format_rate_unit_into;
use crate::painter::{FontStyle, Painter, Rect, TextAlign};
use crate::pill::{
    PillDisplayConfig, PillMetrics, PillStyle, TaskbarDisplayConfig, TaskbarReadoutMotion,
};
use crate::themes::shared::kit::{self, BASE_SEMI, SMALL, SMALL_MED};
use crate::themes::{Theme, ThemeMode, rgb};
use velt_core::{
    MonitorMetrics, NetSpeedOrder, PillSurface, TaskbarLayoutMode, WidgetMetric, WidgetMetricOrder,
};

const FLUENT_WARN_THRESHOLD: f32 = 72.0;
const FLUENT_DANGER_HOT: f32 = 85.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
    Npu,
    Temp,
    #[cfg(feature = "plus")]
    Power,
    #[cfg(feature = "plus")]
    Fan,
}

pub(crate) fn shown(
    metrics: MonitorMetrics,
    order: WidgetMetricOrder,
) -> ([Key; velt_core::WIDGET_METRIC_COUNT], usize) {
    let mut out = [Key::Cpu; velt_core::WIDGET_METRIC_COUNT];
    let mut n = 0usize;
    for &m in order.as_slice() {
        if !metrics.has(m.bit()) {
            continue;
        }
        if n >= out.len() {
            break;
        }
        let key = match m {
            WidgetMetric::Cpu => Some(Key::Cpu),
            WidgetMetric::Memory => Some(Key::Mem),
            WidgetMetric::Network => Some(Key::Net),
            WidgetMetric::Gpu => Some(Key::Gpu),
            WidgetMetric::Disk => Some(Key::Disk),
            WidgetMetric::Npu => Some(Key::Npu),
            WidgetMetric::Temperature => Some(Key::Temp),
            #[cfg(feature = "plus")]
            WidgetMetric::Power => Some(Key::Power),
            #[cfg(feature = "plus")]
            WidgetMetric::Fan => Some(Key::Fan),
            #[cfg(not(feature = "plus"))]
            #[allow(unreachable_patterns)]
            _ => None,
        };
        let Some(key) = key else {
            continue;
        };
        out[n] = key;
        n += 1;
    }
    (out, n)
}

pub(crate) fn metric_label(k: Key) -> &'static str {
    match k {
        Key::Cpu => "CPU",
        Key::Mem => kit::tr("内存", "MEM"),
        Key::Disk => kit::tr("磁盘", "DISK"),
        Key::Net => kit::tr("网络", "NET"),
        Key::Gpu => "GPU",
        Key::Npu => "NPU",
        Key::Temp => kit::tr("温度", "TEMP"),
        #[cfg(feature = "plus")]
        Key::Power => kit::tr("功耗", "PWR"),
        #[cfg(feature = "plus")]
        Key::Fan => kit::tr("风扇", "FAN"),
    }
}

pub(crate) struct Reading {
    pub(crate) ratio: f32,
    pub(crate) warn: bool,
    pub(crate) hot: bool,
}

pub(crate) fn reading(k: Key, m: &PillMetrics, disp_cpu: f32, disp_mem: f32) -> Reading {
    let disp_cpu = if m.cpu_pct.is_some() { disp_cpu } else { 0.0 };
    let (ratio, warn, hot) = match k {
        Key::Cpu => (
            disp_cpu / 100.0,
            disp_cpu >= FLUENT_WARN_THRESHOLD,
            disp_cpu >= FLUENT_DANGER_HOT,
        ),
        Key::Mem => (
            disp_mem / 100.0,
            disp_mem >= FLUENT_WARN_THRESHOLD,
            disp_mem >= FLUENT_DANGER_HOT,
        ),
        Key::Disk => {
            let v = m.disk_pct.unwrap_or(0.0);
            (
                v / 100.0,
                v >= FLUENT_WARN_THRESHOLD,
                v >= FLUENT_DANGER_HOT,
            )
        }
        Key::Gpu => {
            let v = m.gpu_pct.unwrap_or(0.0);
            (
                v / 100.0,
                v >= FLUENT_WARN_THRESHOLD,
                v >= FLUENT_DANGER_HOT,
            )
        }
        Key::Npu => {
            let v = m.npu_pct.unwrap_or(0.0);
            (
                v / 100.0,
                v >= FLUENT_WARN_THRESHOLD,
                v >= FLUENT_DANGER_HOT,
            )
        }
        Key::Temp => {
            let v = m.temp_celsius.unwrap_or(0) as f32;
            ((v / 100.0).clamp(0.0, 1.0), v >= 72.0, v >= 85.0)
        }
        Key::Net => (0.0, false, false),
        #[cfg(feature = "plus")]
        Key::Power => {
            let w = m.power_watts.unwrap_or(0.0).max(0.0);
            ((w / 300.0).clamp(0.0, 1.0), w >= 170.0, w >= 220.0)
        }
        #[cfg(feature = "plus")]
        Key::Fan => {
            if let Some(pct) = m.fan_percent {
                let v = pct as f32;
                (v / 100.0, v >= 68.0, v >= 82.0)
            } else {
                let rpm = m.fan_rpm.unwrap_or(0) as f32;
                ((rpm / 3000.0).clamp(0.0, 1.0), rpm >= 2000.0, rpm >= 2400.0)
            }
        }
    };
    Reading {
        ratio: ratio.clamp(0.0, 1.0),
        warn,
        hot,
    }
}

/// Use the same accent across normal readings; reserve warning colors for load.
fn metric_paint_color(t: &Theme, rd: &Reading) -> D2D1_COLOR_F {
    if rd.hot {
        t.danger
    } else if rd.warn {
        t.amber
    } else {
        t.accent
    }
}
fn value_color(t: &Theme, rd: &Reading) -> D2D1_COLOR_F {
    if rd.hot {
        t.danger
    } else if rd.warn {
        t.amber
    } else {
        t.text_1
    }
}

pub(crate) fn write_value(k: Key, m: &PillMetrics, disp_cpu: f32, disp_mem: f32, buf: &mut String) {
    buf.clear();
    match k {
        Key::Cpu if m.cpu_pct.is_none() => buf.push('—'),
        Key::Gpu if m.gpu_pct.is_none() => buf.push('—'),
        Key::Disk if m.disk_pct.is_none() => buf.push('—'),
        Key::Npu if m.npu_pct.is_none() => buf.push('—'),
        Key::Temp if m.temp_celsius.is_none() => buf.push('—'),
        #[cfg(feature = "plus")]
        Key::Power if m.power_watts.is_none() => buf.push('—'),
        Key::Cpu => {
            let _ = write!(buf, "{:.0}%", disp_cpu.clamp(0.0, 100.0));
        }
        Key::Mem => {
            let _ = write!(buf, "{:.0}%", disp_mem.clamp(0.0, 100.0));
        }
        Key::Disk => {
            let _ = write!(buf, "{:.0}%", m.disk_pct.unwrap_or(0.0).clamp(0.0, 100.0));
        }
        Key::Gpu => {
            let _ = write!(buf, "{:.0}%", m.gpu_pct.unwrap_or(0.0).clamp(0.0, 100.0));
        }
        Key::Npu => {
            let _ = write!(buf, "{:.0}%", m.npu_pct.unwrap_or(0.0).clamp(0.0, 100.0));
        }
        #[cfg(feature = "plus")]
        Key::Power => {
            let _ = write!(buf, "{:.0}W", m.power_watts.unwrap_or(0.0).max(0.0));
        }
        #[cfg(feature = "plus")]
        Key::Fan => match (m.fan_rpm, m.fan_percent) {
            (Some(r), _) if r >= 10_000 => {
                let _ = write!(buf, "{:.1}k", r as f32 / 1000.0);
            }
            (Some(r), _) => {
                let _ = write!(buf, "{r}");
            }
            (None, Some(p)) => {
                let _ = write!(buf, "{p}%");
            }
            (None, None) => {
                buf.push('—');
            }
        },
        Key::Temp => {
            let _ = write!(buf, "{}°C", m.temp_celsius.unwrap_or(0));
        }
        Key::Net => {
            buf.push('—');
        }
    }
}

/// Resolve the pill surface palette: FollowTheme / Frosted / CarbonDark.
pub(crate) fn resolve_theme(base: &Theme, surface: PillSurface) -> (Theme, D2D1_COLOR_F, f32) {
    if base.high_contrast {
        return (*base, base.panel, 1.0);
    }
    match surface {
        PillSurface::FollowTheme => {
            let bg = if base.mode == ThemeMode::Light {
                rgb(0xf8f9fb)
            } else {
                rgb(0x272729)
            };
            (*base, bg, 1.0)
        }
        PillSurface::Frosted => {
            let bg = if base.mode == ThemeMode::Light {
                rgb(0xf8f9fb)
            } else {
                rgb(0x272729)
            };
            (*base, bg, 0.68)
        }
        PillSurface::CarbonDark => {
            let dark = Theme::for_theme(
                base.id,
                ThemeMode::Dark,
                base.accent_color,
                base.custom_accent_hex,
            );
            (dark, rgb(0x1b1c1e), 1.0)
        }
    }
}

fn pill_radius(style: PillStyle) -> f32 {
    match style {
        PillStyle::Compact | PillStyle::Card | PillStyle::Ring => 10.0,
        PillStyle::Micro => 6.0,
    }
}

/// Draw a WinUI 3 Acrylic / Flyout elevated surface with soft drop shadow,
/// gentle top-to-bottom luminance sheen, crisp outer border, and 1px top specular rim.
fn draw_acrylic_surface(
    p: &Painter,
    t: &Theme,
    rect: Rect,
    radius: f32,
    bg: D2D1_COLOR_F,
    alpha_f: f32,
) {
    let shadow_scale = if t.mode == ThemeMode::Dark {
        0.42
    } else {
        0.24
    };
    p.draw_shadow_rounded_rect(rect, radius, shadow_scale);

    // Base fill
    p.fill_rounded_rect(rect, radius, &kit::alpha(bg, alpha_f));

    // Subtle Fluent top luminance sheen (clipped to inner area so corners stay crisp)
    let sheen_top = if t.mode == ThemeMode::Dark {
        kit::alpha(rgb(0xffffff), 0.055 * alpha_f)
    } else {
        kit::alpha(rgb(0xffffff), 0.55 * alpha_f)
    };
    let sheen_bot = kit::alpha(rgb(0xffffff), 0.0);
    let sheen_r = Rect::new(
        rect.x + 1.0,
        rect.y + 1.0,
        (rect.w - 2.0).max(1.0),
        (rect.h * 0.42).max(1.0),
    );
    p.fill_vertical_gradient(sheen_r, &sheen_top, &sheen_bot);

    // Crisp outer elevation rim
    let border_col = if t.mode == ThemeMode::Dark {
        kit::alpha(rgb(0xffffff), 0.11)
    } else {
        kit::alpha(rgb(0x000000), 0.09)
    };
    p.stroke_rounded_rect(rect, radius, 1.0, &border_col);

    // 1px top specular highlight inset inside the rounded corners
    let spec_inset = (radius * 0.85).min(rect.w * 0.25);
    let spec_col = if t.mode == ThemeMode::Dark {
        kit::alpha(rgb(0xffffff), 0.14 * alpha_f)
    } else {
        kit::alpha(rgb(0xffffff), 0.72 * alpha_f)
    };
    if rect.w > spec_inset * 2.0 + 4.0 {
        p.draw_line(
            rect.x + spec_inset,
            rect.y + 1.0,
            rect.x + rect.w - spec_inset,
            rect.y + 1.0,
            1.0,
            &spec_col,
        );
    }
}

/// Crisp stemmed upward arrow (upload indicator).
pub(crate) fn draw_up_arrow(p: &Painter, x: f32, cy: f32, s: f32, color: D2D1_COLOR_F) {
    let mid = x + s * 0.5;
    let top = cy - s * 0.48;
    let bot = cy + s * 0.48;
    let head = s * 0.36;
    p.draw_line(mid, top + 0.4, mid, bot, 1.3, &color);
    p.draw_line(mid - head, top + head, mid, top, 1.3, &color);
    p.draw_line(mid, top, mid + head, top + head, 1.3, &color);
}

/// Crisp stemmed downward arrow (download indicator).
pub(crate) fn draw_down_arrow(p: &Painter, x: f32, cy: f32, s: f32, color: D2D1_COLOR_F) {
    let mid = x + s * 0.5;
    let top = cy - s * 0.48;
    let bot = cy + s * 0.48;
    let head = s * 0.36;
    p.draw_line(mid, top, mid, bot - 0.4, 1.3, &color);
    p.draw_line(mid - head, bot - head, mid, bot, 1.3, &color);
    p.draw_line(mid, bot, mid + head, bot - head, 1.3, &color);
}

/// Fluent clean button: subtle WinUI 3 icon button with bordered hover plate.
pub(crate) fn draw_clean_btn(p: &Painter, t: &Theme, r: Rect, hover: Option<(f32, f32)>) -> bool {
    let hov = hover.is_some_and(|(hx, hy)| r.contains(hx, hy));
    if hov {
        p.fill_rounded_rect(r, 5.0, &t.control_hover);
        p.stroke_rounded_rect(r, 5.0, 1.0, &t.control_line);
    }
    let col = if hov { t.accent } else { t.text_2 };
    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    let s = (r.w.min(r.h) * 0.25).max(4.0);
    // Crisp angled broom icon
    p.draw_line(
        cx + s * 0.18,
        cy - s * 0.95,
        cx - s * 0.12,
        cy + s * 0.08,
        1.45,
        &col,
    );
    p.draw_line(
        cx - s * 0.56,
        cy + s * 0.02,
        cx + s * 0.46,
        cy + s * 0.30,
        1.55,
        &col,
    );
    p.draw_line(
        cx - s * 0.46,
        cy + s * 0.32,
        cx - s * 0.24,
        cy + s * 0.88,
        1.25,
        &col,
    );
    p.draw_line(
        cx - s * 0.10,
        cy + s * 0.42,
        cx + s * 0.04,
        cy + s * 0.96,
        1.25,
        &col,
    );
    p.draw_line(
        cx + s * 0.24,
        cy + s * 0.48,
        cx + s * 0.30,
        cy + s * 0.92,
        1.25,
        &col,
    );
    hov
}

/// Velt’s four bars inside a subtle tinted badge.
fn draw_mark(p: &Painter, t: &Theme, cx: f32, cy: f32, size: f32, with_badge: bool) {
    if with_badge {
        let badge = (size * 1.65).clamp(18.0, 26.0);
        let br = Rect::new(cx - badge * 0.5, cy - badge * 0.5, badge, badge);
        p.fill_rounded_rect(br, 6.0, &kit::alpha(t.accent, 0.11));
        p.stroke_rounded_rect(br, 6.0, 1.0, &kit::alpha(t.accent, 0.18));
    }
    draw_widget_mark(p, cx, cy, size, t.accent);
}

pub(crate) fn draw_widget_mark(p: &Painter, cx: f32, cy: f32, size: f32, color: D2D1_COLOR_F) {
    let bar_w = (size * 0.14).max(1.5);
    let gap = (size * 0.11).max(1.0);
    let x = cx - (bar_w * 4.0 + gap * 3.0) * 0.5;
    for (i, ratio) in [0.36_f32, 1.0, 0.64, 0.28].into_iter().enumerate() {
        let h = size * 0.92 * ratio;
        p.fill_rounded_rect(
            Rect::new(x + i as f32 * (bar_w + gap), cy - h * 0.5, bar_w, h),
            bar_w * 0.5,
            &color,
        );
    }
}

fn draw_ring(
    p: &Painter,
    t: &Theme,
    center: (f32, f32),
    diameter: f32,
    width: f32,
    ratio: f32,
    color: D2D1_COLOR_F,
) {
    let track_a = if t.mode == ThemeMode::Dark {
        0.14
    } else {
        0.10
    };
    p.draw_smooth_progress_ring(
        center.0,
        center.1,
        (diameter - width) * 0.5,
        width,
        ratio,
        kit::alpha(t.ink, track_a),
        color,
    );
}

/// Smooth WinUI 3 area sparkline inside a soft rounded well with live endpoint dot.
fn draw_fluent_spark_well(
    p: &Painter,
    t: &Theme,
    wave_r: Rect,
    spark: &[f32],
    color: D2D1_COLOR_F,
) {
    p.fill_rounded_rect(wave_r, 4.0, &t.subtle);
    p.stroke_rounded_rect(wave_r, 4.0, 1.0, &t.border);
    if spark.len() < 2 || wave_r.w < 8.0 || wave_r.h < 6.0 {
        return;
    }
    let pad_x = 3.0;
    let pad_y = 2.5;
    let iw = (wave_r.w - pad_x * 2.0).max(2.0);
    let ih = (wave_r.h - pad_y * 2.0).max(2.0);
    let step = iw / (spark.len() - 1) as f32;
    let fill = kit::alpha(
        color,
        if t.mode == ThemeMode::Dark {
            0.20
        } else {
            0.15
        },
    );
    let bot_y = wave_r.y + wave_r.h - pad_y;
    let mut prev: Option<(f32, f32)> = None;
    for (si, &v) in spark.iter().enumerate() {
        let px = wave_r.x + pad_x + si as f32 * step;
        let py = bot_y - (v / 100.0).clamp(0.0, 1.0) * ih;
        if let Some((qx, qy)) = prev {
            let top = qy.min(py);
            p.fill_rect(
                Rect::new(qx, top, (px - qx).max(0.8), (bot_y - top).max(0.0)),
                &fill,
            );
            p.draw_line(qx, qy, px, py, 1.35, &color);
        }
        prev = Some((px, py));
    }
    if let Some((lx, ly)) = prev {
        p.fill_circle(lx, ly, 2.2, &color);
    }
}

/// Sleek WinUI 3 rounded ProgressBar with track, semantic fill, and subtle highlight cap.
fn draw_fluent_bar(p: &Painter, t: &Theme, r: Rect, ratio: f32, color: D2D1_COLOR_F) {
    let rad = r.h * 0.5;
    let track_a = if t.mode == ThemeMode::Dark {
        0.14
    } else {
        0.10
    };
    p.fill_rounded_rect(r, rad, &kit::alpha(t.ink, track_a));
    let fw = (r.w * ratio.clamp(0.0, 1.0)).max(0.0);
    if fw > 0.6 {
        let draw_w = fw.max(r.h);
        let fill_r = Rect::new(r.x, r.y, draw_w.min(r.w), r.h);
        p.fill_rounded_rect(fill_r, rad, &color);
    }
}

pub(crate) fn net_pair(cfg_order: NetSpeedOrder, m: &PillMetrics) -> [(bool, Option<u64>); 2] {
    let up = (true, m.tx_bps);
    let down = (false, m.rx_bps);
    match cfg_order {
        NetSpeedOrder::UploadTop => [up, down],
        NetSpeedOrder::DownloadTop => [down, up],
    }
}

pub(crate) fn widget_rate(buf: &mut String, rate: Option<u64>, unit: velt_core::ByteUnit) -> &str {
    match rate {
        Some(rate) => format_rate_unit_into(buf, rate, unit),
        None => "—",
    }
}

fn net_arrow_color(t: &Theme, is_up: bool) -> D2D1_COLOR_F {
    if is_up { t.text_2 } else { t.accent }
}

/// Draw the two-rate net readout in a vertical stack; `inline` lays them side by side.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_net_stack(
    p: &Painter,
    t: &Theme,
    r: Rect,
    order: NetSpeedOrder,
    m: &PillMetrics,
    byte_unit: velt_core::ByteUnit,
    buf: &mut String,
    inline: bool,
    style: FontStyle,
) {
    let pairs = net_pair(order, m);
    let s = style_size(style);
    if inline {
        let mut x = r.x;
        for (is_up, bps) in pairs {
            let acol = net_arrow_color(t, is_up);
            if is_up {
                draw_up_arrow(p, x, r.y + r.h * 0.5, s * 0.66, acol);
            } else {
                draw_down_arrow(p, x, r.y + r.h * 0.5, s * 0.66, acol);
            }
            x += s * 0.92;
            buf.clear();
            let txt = widget_rate(buf, bps, byte_unit);
            p.draw_text(
                txt,
                Rect::new(x, r.y, (r.w - (x - r.x)).max(12.0), r.h),
                style,
                TextAlign::Left,
                &t.text_1,
            );
            let tw = p.measure_text_width(txt, style);
            x += tw + s * 0.85;
        }
    } else {
        let row_h = r.h * 0.5;
        for (i, (is_up, bps)) in pairs.iter().enumerate() {
            let y = r.y + i as f32 * row_h;
            let acol = net_arrow_color(t, *is_up);
            if *is_up {
                draw_up_arrow(p, r.x, y + row_h * 0.5, s * 0.64, acol);
            } else {
                draw_down_arrow(p, r.x, y + row_h * 0.5, s * 0.64, acol);
            }
            buf.clear();
            let txt = widget_rate(buf, *bps, byte_unit);
            p.draw_text(
                txt,
                Rect::new(r.x + s * 0.92, y, (r.w - s * 0.92).max(12.0), row_h),
                style,
                TextAlign::Left,
                &t.text_1,
            );
        }
    }
}

pub(crate) fn style_size(style: FontStyle) -> f32 {
    match style {
        FontStyle::FluentSmall => 12.0,
        FontStyle::FluentSmallMed => 12.0,
        _ => 14.0,
    }
}

/// Subtle Windows 11 taskbar hover plate.
fn draw_taskbar_hover_plate(p: &Painter, t: &Theme, rect: Rect) {
    let plate = Rect::new(
        rect.x + 1.0,
        rect.y + 2.0,
        (rect.w - 2.0).max(4.0),
        (rect.h - 4.0).max(4.0),
    );
    let fill = if t.mode == ThemeMode::Dark {
        kit::alpha(rgb(0xffffff), 0.08)
    } else {
        kit::alpha(rgb(0x000000), 0.05)
    };
    let rim = if t.mode == ThemeMode::Dark {
        kit::alpha(rgb(0xffffff), 0.10)
    } else {
        kit::alpha(rgb(0x000000), 0.07)
    };
    p.fill_rounded_rect(plate, 5.0, &fill);
    p.stroke_rounded_rect(plate, 5.0, 1.0, &rim);
}

// ─────────────────────────────────────────────────────────────────────────────
// Floating pill
// ─────────────────────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_floating_pill(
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
    let (t, bg, surface_mul) = resolve_theme(base_theme, cfg.surface);
    let alpha_f = (cfg.opacity_pct.clamp(20, 100) as f32 / 100.0) * surface_mul;
    let radius = pill_radius(cfg.style);

    if draw_shell {
        draw_acrylic_surface(painter, &t, rect, radius, bg, alpha_f);
    }

    let (keys, n) = shown(cfg.metrics, cfg.metric_order);
    let mut clean_r = Rect::new(
        rect.x + rect.w - 36.0,
        rect.y + (rect.h - 28.0) * 0.5,
        28.0,
        28.0,
    );

    match cfg.style {
        PillStyle::Compact => {
            // Capsule bar: Accent badge mark | metric cells (inset hairlines + inset rounded bars) | clean button.
            let em = (rect.h / 3.7).clamp(10.0, 16.0);
            let mark_w = 2.9 * em;
            let cy = rect.y + rect.h * 0.5;
            draw_mark(
                painter,
                &t,
                rect.x + mark_w * 0.5,
                cy,
                13.0_f32.min(em * 1.05),
                true,
            );

            let clean_cell_w = 3.2 * em;
            let clean_sz = (2.2 * em).clamp(24.0, 32.0);
            clean_r = Rect::new(
                rect.x + rect.w - clean_cell_w + (clean_cell_w - clean_sz) * 0.5,
                rect.y + (rect.h - clean_sz) * 0.5,
                clean_sz,
                clean_sz,
            );

            let mut needs = [0.0_f32; 10];
            let mut need_sum = 0.0_f32;
            for (i, &k) in keys[..n].iter().enumerate() {
                needs[i] = if k == Key::Net { 7.2 * em } else { 4.4 * em };
                need_sum += needs[i];
            }
            let avail = (rect.w - mark_w - clean_cell_w).max(20.0);
            let mut cx = rect.x + mark_w;
            let end_x = rect.x + rect.w - clean_cell_w;
            let div_inset = (rect.h * 0.22).clamp(6.0, 12.0);
            let div_col = t.border;

            for (i, &k) in keys[..n].iter().enumerate() {
                let frac = if need_sum > 0.0 {
                    needs[i] / need_sum
                } else {
                    1.0
                };
                let w = (avail * frac).min(end_x - cx).max(0.0);
                if w < 16.0 {
                    break;
                }
                let cell = Rect::new(cx, rect.y, w, rect.h);
                let sx = cell.x.round() + 0.5;
                painter.draw_line(
                    sx,
                    cell.y + div_inset,
                    sx,
                    cell.y + cell.h - div_inset,
                    1.0,
                    &div_col,
                );
                let pad_x = (0.75 * em).clamp(7.0, 12.0);
                let inner = Rect::new(
                    cell.x + pad_x,
                    cell.y,
                    (cell.w - pad_x * 2.0).max(8.0),
                    cell.h,
                );
                if k == Key::Net {
                    draw_net_stack(
                        painter,
                        &t,
                        Rect::new(inner.x, cell.y + cell.h * 0.16, inner.w, cell.h * 0.68),
                        cfg.net_speed_order,
                        &metrics,
                        cfg.byte_unit,
                        text_buf,
                        false,
                        SMALL,
                    );
                } else {
                    let rd = reading(k, &metrics, disp_cpu, disp_mem);
                    let bar_col = metric_paint_color(&t, &rd);
                    let vcol = value_color(&t, &rd);
                    let label_on = cfg.show_labels;
                    let bar_space = if cfg.show_bars { 6.0 } else { 0.0 };
                    let content_h = cell.h - bar_space;
                    if label_on {
                        let top = cell.y + (content_h - 29.0).max(2.0) * 0.5;
                        painter.draw_text(
                            metric_label(k),
                            Rect::new(inner.x, top, inner.w, 13.0),
                            SMALL,
                            TextAlign::Left,
                            &t.text_2,
                        );
                        write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                        painter.draw_text(
                            text_buf.as_str(),
                            Rect::new(inner.x, top + 12.5, inner.w, 18.0),
                            BASE_SEMI,
                            TextAlign::Left,
                            &vcol,
                        );
                    } else {
                        let top = cell.y + (content_h - 19.0).max(2.0) * 0.5;
                        write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                        painter.draw_text(
                            text_buf.as_str(),
                            Rect::new(inner.x, top, inner.w, 19.0),
                            BASE_SEMI,
                            TextAlign::Left,
                            &vcol,
                        );
                    }
                    if cfg.show_bars {
                        let bar = Rect::new(inner.x, cell.y + cell.h - 6.0, inner.w, 2.5);
                        draw_fluent_bar(painter, &t, bar, rd.ratio, bar_col);
                    }
                }
                cx += w;
            }
            let ex = end_x.round() + 0.5;
            painter.draw_line(
                ex,
                rect.y + div_inset,
                ex,
                rect.y + rect.h - div_inset,
                1.0,
                &div_col,
            );
            draw_clean_btn(painter, &t, clean_r, hover);
        }
        PillStyle::Card => {
            // WinUI 3 Flyout panel: structured header + hairline + metric rows with
            // CPU area sparkline well and WinUI 3 rounded progress bars.
            let em = (rect.w / 19.5).clamp(10.0, 16.0);
            let head_h = 2.9 * em;
            let pad_b = 0.5 * em;
            let cy = rect.y + head_h * 0.5;

            draw_mark(painter, &t, rect.x + 1.35 * em, cy, em * 0.95, true);
            painter.draw_text(
                kit::tr("系统性能", "System performance"),
                Rect::new(rect.x + 2.45 * em, rect.y, rect.w - 4.8 * em, head_h),
                SMALL_MED,
                TextAlign::Left,
                &t.text_1,
            );
            let clean_sz = (2.0 * em).clamp(24.0, 28.0);
            clean_r = Rect::new(
                rect.x + rect.w - 0.8 * em - clean_sz,
                rect.y + (head_h - clean_sz) * 0.5,
                clean_sz,
                clean_sz,
            );
            draw_clean_btn(painter, &t, clean_r, hover);

            // Crisp header separator
            let sep_y = (rect.y + head_h).round() + 0.5;
            painter.draw_line(
                rect.x + 0.8 * em,
                sep_y,
                rect.x + rect.w - 0.8 * em,
                sep_y,
                1.0,
                &t.border,
            );

            let rows_n = n.max(1);
            let avail_h = (rect.h - head_h - pad_b - 2.0).max(20.0);
            let row_h = (avail_h / rows_n as f32).clamp(18.0, 2.75 * em);
            let mw = 0.55 * em;
            for (i, &k) in keys[..n].iter().enumerate() {
                let ry = rect.y + head_h + 2.0 + i as f32 * row_h;
                let row = Rect::new(rect.x + mw, ry, rect.w - 2.0 * mw, row_h);
                let hov = hover.is_some_and(|(hx, hy)| row.contains(hx, hy));
                if hov {
                    painter.fill_rounded_rect(row, 6.0, &t.hover);
                }
                let mut cx = row.x + 0.6 * em;
                if cfg.show_labels {
                    // Subtle metric color dot before label for instant scanning
                    let rd = reading(k, &metrics, disp_cpu, disp_mem);
                    let dot_c = metric_paint_color(&t, &rd);
                    painter.fill_circle(cx + 2.5, row.y + row.h * 0.5, 2.5, &dot_c);
                    painter.draw_text(
                        metric_label(k),
                        Rect::new(cx + 9.0, row.y, 2.6 * em, row.h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
                cx += if cfg.show_labels {
                    2.6 * em + 12.0
                } else {
                    0.0
                };
                let value_w = 3.6 * em;
                let mid_w = (row.x + row.w - 0.6 * em - value_w - cx - 0.6 * em).max(20.0);
                if k == Key::Net {
                    draw_net_stack(
                        painter,
                        &t,
                        Rect::new(cx, row.y, mid_w + value_w, row.h),
                        cfg.net_speed_order,
                        &metrics,
                        cfg.byte_unit,
                        text_buf,
                        true,
                        SMALL,
                    );
                } else {
                    let rd = reading(k, &metrics, disp_cpu, disp_mem);
                    let color = metric_paint_color(&t, &rd);
                    if cfg.show_bars {
                        if k == Key::Cpu {
                            let wh = (1.65 * em).min(row.h - 4.0).max(10.0);
                            let wave_r = Rect::new(cx, row.y + (row.h - wh) * 0.5, mid_w, wh);
                            draw_fluent_spark_well(painter, &t, wave_r, &metrics.cpu_spark, color);
                        } else {
                            let bh = 5.0_f32;
                            let bar_r = Rect::new(cx, row.y + (row.h - bh) * 0.5, mid_w, bh);
                            draw_fluent_bar(painter, &t, bar_r, rd.ratio, color);
                        }
                    }
                    write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                    let vcol = value_color(&t, &rd);
                    painter.draw_text(
                        text_buf.as_str(),
                        Rect::new(row.x + row.w - 0.6 * em - value_w, row.y, value_w, row.h),
                        BASE_SEMI,
                        TextAlign::Right,
                        &vcol,
                    );
                }
            }
        }
        PillStyle::Micro => {
            // Slim strip: crisp 6px Acrylic bar with inset hairline separators and mini rings.
            let em = (rect.h / 2.35).clamp(10.0, 16.0);
            let pad = 0.85 * em;
            let mut cx = rect.x + pad;
            let cy = rect.y + rect.h * 0.5;
            let end_x = rect.x + rect.w - pad;
            let sep_h = rect.h * 0.46;
            for (idx, &k) in keys[..n].iter().enumerate() {
                if cx + 22.0 > end_x {
                    break;
                }
                if idx > 0 {
                    let sx = (cx - 0.55 * em).round() + 0.5;
                    painter.draw_line(sx, cy - sep_h * 0.5, sx, cy + sep_h * 0.5, 1.0, &t.border);
                }
                let rd = reading(k, &metrics, disp_cpu, disp_mem);
                if k == Key::Net {
                    let pairs = net_pair(cfg.net_speed_order, &metrics);
                    let mut w_need = 0.0_f32;
                    for (_is_up, bps) in pairs {
                        text_buf.clear();
                        let txt = widget_rate(text_buf, bps, cfg.byte_unit);
                        w_need += em * 0.92 + painter.measure_text_width(txt, SMALL) + em * 0.8;
                    }
                    let w = (w_need - em * 0.8).min(end_x - cx);
                    draw_net_stack(
                        painter,
                        &t,
                        Rect::new(cx, rect.y, w, rect.h),
                        cfg.net_speed_order,
                        &metrics,
                        cfg.byte_unit,
                        text_buf,
                        true,
                        SMALL,
                    );
                    cx += w + 1.15 * em;
                    continue;
                }
                let col = metric_paint_color(&t, &rd);
                if cfg.show_bars {
                    let d = 1.15 * em;
                    draw_ring(
                        painter,
                        &t,
                        (cx + d * 0.5, cy),
                        d,
                        (d * 0.20).max(2.0),
                        rd.ratio,
                        col,
                    );
                    cx += d + 0.42 * em;
                } else {
                    painter.fill_circle(cx + 2.5, cy, 2.5, &col);
                    cx += 9.0;
                }
                if cfg.show_labels {
                    let lbl = metric_label(k);
                    painter.draw_text(
                        lbl,
                        Rect::new(cx, rect.y, 60.0, rect.h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                    cx += painter.measure_text_width(lbl, SMALL) + 0.4 * em;
                }
                write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                let tw = (painter
                    .measure_text_width(text_buf.as_str(), BASE_SEMI)
                    .ceil()
                    + 2.0)
                    .max(2.0 * em);
                let vcol = value_color(&t, &rd);
                painter.draw_text(
                    text_buf.as_str(),
                    Rect::new(cx, rect.y, tw.min(end_x - cx), rect.h),
                    BASE_SEMI,
                    TextAlign::Left,
                    &vcol,
                );
                cx += tw + 1.15 * em;
            }
        }
        PillStyle::Ring => {
            // Lay out three gauges per row, reserving a separate network footer.
            let mut picks = [Key::Cpu; velt_core::WIDGET_METRIC_COUNT];
            let mut pn = 0usize;
            let net_on = keys[..n].contains(&Key::Net);
            for &k in &keys[..n] {
                if k != Key::Net {
                    picks[pn] = k;
                    pn += 1;
                }
            }
            let pad = (rect.w * 0.065).clamp(9.0, 16.0);
            if pn == 0 {
                if let Some(out) = clean_btn_out {
                    *out = None;
                }
                draw_net_stack(
                    painter,
                    &t,
                    Rect::new(
                        rect.x + pad,
                        rect.y + (rect.h - 34.0) * 0.5,
                        rect.w - 2.0 * pad,
                        34.0,
                    ),
                    cfg.net_speed_order,
                    &metrics,
                    cfg.byte_unit,
                    text_buf,
                    false,
                    SMALL,
                );
                return;
            }
            let net_h = if net_on { 36.0 } else { 0.0 };
            let label_h = if cfg.show_labels { 16.0 } else { 0.0 };
            let rows = pn.div_ceil(3);
            let cols = pn.min(3) as f32;
            let row_h = ((rect.h - pad * 2.0 - net_h) / rows as f32).max(24.0);
            let gap = (rect.w / (cols * 7.5)).clamp(8.0, 18.0);
            let max_d = ((rect.w - pad * 2.0 - gap * (cols - 1.0)) / cols).max(16.0);
            let d = max_d.min((row_h - label_h - 4.0).max(16.0));
            for (idx, &k) in picks[..pn].iter().enumerate() {
                let row = idx / 3;
                let num = (pn - row * 3).min(3) as f32;
                let total_w = d * num + gap * (num - 1.0);
                let x = rect.x + (rect.w - total_w) * 0.5 + (idx % 3) as f32 * (d + gap);
                let y =
                    rect.y + pad + row as f32 * row_h + (row_h - d - label_h - 4.0).max(0.0) * 0.5;
                let rd = reading(k, &metrics, disp_cpu, disp_mem);
                let col = metric_paint_color(&t, &rd);
                let c = (x + d * 0.5, y + d * 0.5);
                let stroke = (d * 0.105).clamp(3.4, 6.5);
                // Soft inner tint disk
                painter.fill_circle(
                    c.0,
                    c.1,
                    (d * 0.5 - stroke).max(4.0),
                    &kit::alpha(col, 0.06),
                );
                draw_ring(painter, &t, c, d, stroke, rd.ratio, col);
                write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                let vcol = value_color(&t, &rd);
                painter.draw_text(
                    text_buf.as_str(),
                    Rect::new(x, y, d, d),
                    BASE_SEMI,
                    TextAlign::Center,
                    &vcol,
                );
                if cfg.show_labels {
                    painter.draw_text(
                        metric_label(k),
                        Rect::new(x - 8.0, y + d + 4.0, d + 16.0, label_h),
                        SMALL,
                        TextAlign::Center,
                        &t.text_2,
                    );
                }
            }
            if net_on {
                let footer_r = Rect::new(
                    rect.x + pad,
                    rect.y + rect.h - pad - net_h + 2.0,
                    (rect.w - 2.0 * pad).max(20.0),
                    (net_h - 4.0).max(16.0),
                );
                painter.fill_rounded_rect(footer_r, 6.0, &t.subtle);
                painter.stroke_rounded_rect(footer_r, 6.0, 1.0, &t.border);
                let inner = Rect::new(
                    footer_r.x + 8.0,
                    footer_r.y + 2.0,
                    (footer_r.w - 16.0).max(16.0),
                    (footer_r.h - 4.0).max(12.0),
                );
                draw_net_stack(
                    painter,
                    &t,
                    inner,
                    cfg.net_speed_order,
                    &metrics,
                    cfg.byte_unit,
                    text_buf,
                    inner.w >= 174.0,
                    SMALL,
                );
            }
        }
    }
    if let Some(out) = clean_btn_out {
        *out = if cfg.style == PillStyle::Ring {
            None
        } else {
            Some(clean_r)
        };
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_taskbar_vertical(
    painter: &Painter,
    t: &Theme,
    rect: Rect,
    cfg: &TaskbarDisplayConfig,
    metrics: PillMetrics,
    disp_cpu: f32,
    disp_mem: f32,
    text_buf: &mut String,
    keys: &[Key],
    hovered: bool,
    motion: Option<TaskbarReadoutMotion>,
) {
    if hovered {
        draw_taskbar_hover_plate(painter, t, rect);
    }
    let n = keys.len();
    let avail_h = (rect.h - 6.0).max(1.0);
    let row_h = (avail_h / n.max(1) as f32).clamp(16.0, 48.0);
    let mut y = rect.y + (rect.h - row_h * n as f32).max(0.0) * 0.5;
    let bar_x = rect.x + 6.0;
    let bar_w = (rect.w - 12.0).max(8.0);
    for (i, &k) in keys.iter().enumerate() {
        if i > 0 {
            let _chrome = motion.and_then(|m| m.chrome(painter, rect));
            painter.draw_line(
                rect.x + 8.0,
                y.round() + 0.5,
                rect.x + rect.w - 8.0,
                y.round() + 0.5,
                1.0,
                &t.border,
            );
        }
        let row = Rect::new(rect.x, y, rect.w, row_h);
        let _metric = motion.map(|m| m.draw(painter, i, row));
        if k == Key::Net {
            draw_net_stack(
                painter,
                t,
                Rect::new(
                    rect.x + 4.0,
                    row.y + 2.0,
                    rect.w - 8.0,
                    (row.h - 4.0).max(12.0),
                ),
                cfg.net_speed_order,
                &metrics,
                cfg.byte_unit,
                text_buf,
                false,
                SMALL,
            );
        } else {
            let rd = reading(k, &metrics, disp_cpu, disp_mem);
            write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
            let vcol = value_color(t, &rd);
            let bar_col = metric_paint_color(t, &rd);
            let bar_h = 2.5_f32.min((row_h * 0.12).max(1.5));
            let text_bottom = row.y + row.h - bar_h - 3.0;
            if cfg.show_labels && row.h >= 24.0 {
                let half = (text_bottom - row.y) * 0.5;
                painter.draw_text(
                    metric_label(k),
                    Rect::new(row.x + 2.0, row.y, row.w - 4.0, half),
                    FontStyle::FluentSmall,
                    TextAlign::Center,
                    &t.text_2,
                );
                painter.draw_text(
                    text_buf.as_str(),
                    Rect::new(row.x + 2.0, row.y + half, row.w - 4.0, half),
                    SMALL_MED,
                    TextAlign::Center,
                    &vcol,
                );
            } else {
                painter.draw_text(
                    text_buf.as_str(),
                    Rect::new(
                        row.x + 2.0,
                        row.y,
                        row.w - 4.0,
                        (text_bottom - row.y).max(8.0),
                    ),
                    SMALL_MED,
                    TextAlign::Center,
                    &vcol,
                );
            }
            if row.h >= 20.0 {
                let track = Rect::new(bar_x, text_bottom + 1.0, bar_w, bar_h);
                draw_fluent_bar(painter, t, track, rd.ratio, bar_col);
            }
        }
        y += row_h;
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Theme-specific sizing inferred from the prototype's em-based faces.
// ─────────────────────────────────────────────────────────────────────────────

fn pill_em(cfg: &PillDisplayConfig) -> f32 {
    match cfg.density {
        velt_core::WidgetDensity::Compact => 13.0 * 0.88,
        velt_core::WidgetDensity::Comfortable => 13.0 * 1.18,
        _ => 13.0,
    }
}

pub(crate) fn pill_dimensions(
    cfg: &PillDisplayConfig,
    _has_gpu_sample: bool,
    _has_disk_sample: bool,
) -> (f32, f32) {
    let (keys, n) = shown(cfg.metrics, cfg.metric_order);
    let em = pill_em(cfg);
    let te = em.max(12.8);
    match cfg.style {
        PillStyle::Compact => {
            let mut w = (2.9 + 3.2) * em;
            for &k in &keys[..n] {
                w += if k == Key::Net { 7.2 * te } else { 4.4 * te };
            }
            if n == 0 {
                w += 4.4 * te;
            }
            (w.max(180.0), 3.7 * em)
        }
        PillStyle::Card => {
            let rows = n.max(1) as f32;
            ((19.5 * em).max(260.0), (3.35 + 2.75 * rows) * em)
        }
        PillStyle::Micro => {
            let mut w = 1.8 * em;
            let mut items = 0.0_f32;
            for &k in &keys[..n] {
                let kw = if k == Key::Net {
                    12.8 * te
                } else {
                    2.2 * em
                        + if cfg.show_labels { 2.0 * te } else { 0.0 }
                        + if cfg.show_bars { 1.55 * em } else { 0.0 }
                };
                w += kw;
                items += 1.0;
            }
            if items > 0.0 {
                w += (items - 1.0) * 1.15 * em;
            } else {
                w += 4.0 * em;
            }
            ((w + 12.0).max(128.0), 2.35 * em)
        }
        PillStyle::Ring => {
            let net = keys[..n].contains(&Key::Net);
            let pn = n - usize::from(net);
            if pn == 0 {
                return (10.0 * te, 4.2 * em);
            }
            let cols = pn.min(3) as f32;
            let w =
                ((2.0 + cols * 4.5 + cols - 1.0) * te).max(if net { 10.0 * te } else { 8.0 * te });
            let row_h = 4.5 * te + if cfg.show_labels { 20.0 } else { 4.0 };
            (
                w,
                2.0 * em + pn.div_ceil(3) as f32 * row_h + if net { 36.0 } else { 0.0 },
            )
        }
    }
}

pub(crate) fn taskbar_spacing(cfg: &TaskbarDisplayConfig) -> f32 {
    match cfg.density {
        velt_core::WidgetDensity::Compact => -4.0,
        velt_core::WidgetDensity::Standard => 0.0,
        velt_core::WidgetDensity::Comfortable => 4.0,
    }
}

pub(crate) fn taskbar_dimensions(cfg: &TaskbarDisplayConfig, neutral: bool) -> (f32, f32) {
    let (keys, n) = shown(cfg.metrics, cfg.metric_order);
    let fs = (cfg.font_scale_pct.clamp(85, 160) as f32) / 100.0;
    let delta = taskbar_spacing(cfg);
    let has_net = keys[..n].contains(&Key::Net);
    let scalars = n - usize::from(has_net);
    let badge = if cfg.show_tray_preview {
        crate::pill::TASKBAR_PREVIEW_SPACE
    } else {
        0.0
    };
    if cfg.vertical {
        let row_h = if cfg.show_labels || has_net {
            42.0
        } else {
            30.0
        };
        let h = 6.0 + n.max(1) as f32 * ((row_h + delta) * fs).clamp(20.0, 48.0);
        let vw = if has_net { 92.0 * fs } else { 64.0 * fs };
        return (vw.max(48.0), h + badge);
    }
    let band_h = ((36.0 + delta) * (1.0 + (fs - 1.0).max(0.0) * 0.45))
        .round()
        .min(44.0);
    let gap = if neutral { 14.0 } else { 12.0 } + delta;
    let w = match cfg.layout_mode {
        TaskbarLayoutMode::CompactSingle | TaskbarLayoutMode::DualRow => {
            let scalar_w = if cfg.layout_mode == TaskbarLayoutMode::CompactSingle {
                (if neutral { 76.0 } else { 94.0 }) - if cfg.show_labels { 0.0 } else { 32.0 }
            } else if neutral {
                59.0
            } else {
                58.0
            };
            (16.0
                + scalars as f32 * scalar_w
                + if has_net { 94.0 } else { 0.0 }
                + n.saturating_sub(1) as f32 * gap)
                * fs
        }
        TaskbarLayoutMode::SplitDual => {
            let pairs = scalars.div_ceil(2);
            let pair_w = (if cfg.show_labels { 114.0 } else { 84.0 }) + delta;
            let gaps = (pairs + usize::from(has_net)).saturating_sub(1);
            8.0 + (pairs as f32 * pair_w + if has_net { 108.0 } else { 0.0 }) * fs
                + if neutral { 0.0 } else { gaps as f32 * 5.0 }
        }
    };
    (w.max(64.0) + badge, band_h)
}

// ─────────────────────────────────────────────────────────────────────────────
// Taskbar readout
// ─────────────────────────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_taskbar_widget(
    painter: &Painter,
    base_theme: &Theme,
    rect: Rect,
    cfg: &TaskbarDisplayConfig,
    metrics: PillMetrics,
    disp_cpu: f32,
    disp_mem: f32,
    text_buf: &mut String,
    hovered: bool,
    motion: Option<TaskbarReadoutMotion>,
) {
    let t = if cfg.dark_taskbar {
        Theme::for_theme(
            base_theme.id,
            ThemeMode::Dark,
            base_theme.accent_color,
            base_theme.custom_accent_hex,
        )
    } else {
        Theme::for_theme(
            base_theme.id,
            ThemeMode::Light,
            base_theme.accent_color,
            base_theme.custom_accent_hex,
        )
    };
    let (keys, n) = shown(cfg.metrics, cfg.metric_order);
    let rect = crate::pill::reserve_taskbar_preview(painter, &t, rect, cfg, &metrics, motion);
    let scale = (cfg.font_scale_pct as f32 / 100.0).clamp(0.85, 1.6);
    if cfg.vertical {
        draw_taskbar_vertical(
            painter,
            &t,
            rect,
            cfg,
            metrics,
            disp_cpu,
            disp_mem,
            text_buf,
            &keys[..n],
            hovered,
            motion,
        );
        return;
    }
    let cy = rect.y + rect.h * 0.5;

    match cfg.layout_mode {
        TaskbarLayoutMode::CompactSingle => {
            if hovered {
                draw_taskbar_hover_plate(painter, &t, rect);
            }
            let mut cx = rect.x + 8.0 * scale;
            let gap = (12.0 + taskbar_spacing(cfg)) * scale;
            let div_h = (rect.h * 0.44).clamp(10.0, 16.0);
            for (idx, &k) in keys[..n].iter().enumerate() {
                if idx > 0 {
                    let _chrome = motion.and_then(|m| m.chrome(painter, rect));
                    let sx = (cx - gap * 0.5).round() + 0.5;
                    painter.draw_line(
                        sx,
                        cy - div_h * 0.5,
                        sx,
                        cy + div_h * 0.5,
                        1.0,
                        &kit::alpha(t.ink, 0.14),
                    );
                }
                let rd = reading(k, &metrics, disp_cpu, disp_mem);
                if k == Key::Net {
                    let w = (92.0 * scale).min(rect.x + rect.w - cx - 2.0);
                    if w > 24.0 {
                        let slot = Rect::new(cx, rect.y + 2.0, w, (rect.h - 4.0).max(20.0));
                        let _metric = motion.map(|m| m.draw(painter, idx, slot));
                        draw_net_stack(
                            painter,
                            &t,
                            slot,
                            cfg.net_speed_order,
                            &metrics,
                            cfg.byte_unit,
                            text_buf,
                            false,
                            SMALL,
                        );
                    }
                    cx += w + gap;
                    continue;
                }
                let col = metric_paint_color(&t, &rd);
                let d = 13.5_f32 * scale;
                let lbl = metric_label(k);
                let lbl_width = if cfg.show_labels {
                    painter.measure_text_width(lbl, SMALL) + 4.0 * scale
                } else {
                    0.0
                };
                write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                let vw = (painter
                    .measure_text_width(text_buf.as_str(), SMALL_MED)
                    .ceil()
                    + 2.0)
                    .max(22.0);
                let lbl_x = cx + d + 5.0 * scale;
                let value_x = lbl_x + lbl_width;
                let end = value_x + vw;
                if end > rect.x + rect.w - 2.0 {
                    break;
                }
                let slot = Rect::new(cx, rect.y, end - cx, rect.h);
                let _metric = motion.map(|m| m.draw(painter, idx, slot));
                draw_ring(
                    painter,
                    &t,
                    (cx + d * 0.5, cy),
                    d,
                    2.4 * scale,
                    rd.ratio,
                    col,
                );
                if cfg.show_labels {
                    painter.draw_text(
                        lbl,
                        Rect::new(lbl_x, rect.y, lbl_width, rect.h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
                painter.draw_text(
                    text_buf.as_str(),
                    Rect::new(value_x, rect.y, vw, rect.h),
                    SMALL_MED,
                    TextAlign::Left,
                    &value_color(&t, &rd),
                );
                cx = end + gap;
            }
        }
        TaskbarLayoutMode::DualRow => {
            if hovered {
                draw_taskbar_hover_plate(painter, &t, rect);
            }
            let mut cx = rect.x + 8.0 * scale;
            let gap = (12.0 + taskbar_spacing(cfg)) * scale;
            for (idx, &k) in keys[..n].iter().enumerate() {
                let width = if k == Key::Net {
                    92.0 * scale
                } else {
                    3.5 + 53.5 * scale
                };
                let _metric =
                    motion.map(|m| m.draw(painter, idx, Rect::new(cx, rect.y, width, rect.h)));
                let rd = reading(k, &metrics, disp_cpu, disp_mem);
                if k == Key::Net {
                    let w = (92.0 * scale).min(rect.x + rect.w - cx - 2.0);
                    if w > 24.0 {
                        draw_net_stack(
                            painter,
                            &t,
                            Rect::new(cx, rect.y + 2.0, w, (rect.h - 4.0).max(20.0)),
                            cfg.net_speed_order,
                            &metrics,
                            cfg.byte_unit,
                            text_buf,
                            false,
                            SMALL,
                        );
                    }
                    cx += w + gap;
                    continue;
                }
                let col_w = 46.0 * scale;
                if cx + 3.5 + 7.5 * scale + col_w > rect.x + rect.w + 0.5 {
                    break;
                }
                // Sleek 3.5px rounded vertical meter bar
                let bh = (rect.h - 8.0).clamp(16.0, 26.0 * scale);
                let by = rect.y + (rect.h - bh) * 0.5;
                let bar = Rect::new(cx, by, 3.5, bh);
                let track_a = if t.mode == ThemeMode::Dark {
                    0.16
                } else {
                    0.11
                };
                painter.fill_rounded_rect(bar, 1.75, &kit::alpha(t.ink, track_a));
                let fh = bh * rd.ratio;
                if fh > 1.0 {
                    let bar_col = metric_paint_color(&t, &rd);
                    painter.fill_rounded_rect(
                        Rect::new(bar.x, by + bh - fh, 3.5, fh.max(3.5).min(bh)),
                        1.75,
                        &bar_col,
                    );
                }
                cx += 3.5 + 7.5 * scale;
                write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                let vcol = value_color(&t, &rd);
                // Tight value-over-label vertical rhythm
                let stack_h = (rect.h - 4.0).max(20.0);
                let stack_top = rect.y + (rect.h - stack_h) * 0.5;
                painter.draw_text(
                    text_buf.as_str(),
                    Rect::new(
                        cx,
                        stack_top,
                        col_w,
                        if cfg.show_labels {
                            stack_h * 0.54
                        } else {
                            stack_h
                        },
                    ),
                    SMALL_MED,
                    TextAlign::Left,
                    &vcol,
                );
                if cfg.show_labels {
                    painter.draw_text(
                        metric_label(k),
                        Rect::new(cx, stack_top + stack_h * 0.48, col_w, stack_h * 0.50),
                        FontStyle::FluentSmall,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
                cx += col_w + gap;
                if cx > rect.x + rect.w - 12.0 {
                    break;
                }
            }
        }
        TaskbarLayoutMode::SplitDual => {
            // Authentic WinUI 3 Control Plates: subtle fill + hairline border + bottom bevel edge.
            let mut keys2 = [Key::Cpu; 8];
            let mut kn = 0usize;
            let mut net_on = false;
            for &k in &keys[..n] {
                if k == Key::Net {
                    net_on = true;
                } else if kn < 8 {
                    keys2[kn] = k;
                    kn += 1;
                }
            }
            let gap = 5.0_f32;
            let plate_h = (34.0 * scale).min(rect.h - 2.0).max(rect.h.min(22.0));
            let py = rect.y + (rect.h - plate_h) * 0.5;
            let pair_w =
                ((if cfg.show_labels { 114.0 } else { 84.0 }) + taskbar_spacing(cfg)) * scale;
            let pad = (8.0 * scale).max(5.0);
            let bar_w = 30.0 * scale;
            let inner_gap = 5.5 * scale;
            let mut cx = rect.x + 4.0;
            let pair_n = kn.div_ceil(2);

            let draw_plate = |r: Rect| {
                let _chrome = motion.and_then(|m| m.chrome(painter, r));
                let fill = if hovered { t.control_hover } else { t.control };
                painter.fill_rounded_rect(r, 5.0, &fill);
                painter.stroke_rounded_rect(r, 5.0, 1.0, &t.control_line);
                // Signature WinUI 3 bottom bevel highlight/edge
                if r.w > 12.0 {
                    painter.draw_line(
                        r.x + 5.0,
                        r.y + r.h - 0.5,
                        r.x + r.w - 5.0,
                        r.y + r.h - 0.5,
                        1.0,
                        &t.control_edge,
                    );
                }
            };

            for p in 0..pair_n {
                let remaining = rect.x + rect.w - cx - 4.0;
                if remaining < 48.0 {
                    break;
                }
                let w = pair_w.min(remaining);
                let plate = Rect::new(cx, py, w, plate_h);
                draw_plate(plate);
                let inner_x = plate.x + pad;
                let inner_w = (plate.w - pad * 2.0).max(20.0);
                let row_h = (plate.h - 2.0) * 0.5;
                for j in 0..2 {
                    let idx = p * 2 + j;
                    if idx >= kn {
                        break;
                    }
                    let k = keys2[idx];
                    let rd = reading(k, &metrics, disp_cpu, disp_mem);
                    let row = Rect::new(inner_x, plate.y + 1.0 + j as f32 * row_h, inner_w, row_h);
                    let _metric = motion.map(|m| m.draw(painter, idx, row));
                    write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                    let val_w = (painter
                        .measure_text_width(text_buf.as_str(), SMALL_MED)
                        .ceil()
                        + 2.0)
                        .min(row.w);
                    let label = metric_label(k);
                    let lab_w = if cfg.show_labels {
                        let width = (painter.measure_text_width(label, SMALL).ceil() + 2.0)
                            .min((row.w - val_w - inner_gap).max(0.0));
                        painter.draw_text(
                            label,
                            Rect::new(row.x, row.y, width, row.h),
                            SMALL,
                            TextAlign::Left,
                            &t.text_2,
                        );
                        width + inner_gap
                    } else {
                        0.0
                    };
                    let bar_x = row.x + lab_w;
                    let bar_avail = (row.x + row.w - val_w - inner_gap - bar_x).max(0.0);
                    let bw = bar_w.min(bar_avail);
                    if bw > 2.0 {
                        let bar = Rect::new(bar_x, row.y + (row.h - 3.5) * 0.5, bw, 3.5);
                        draw_fluent_bar(painter, &t, bar, rd.ratio, metric_paint_color(&t, &rd));
                    }
                    let vcol = value_color(&t, &rd);
                    painter.draw_text(
                        text_buf.as_str(),
                        Rect::new(row.x + row.w - val_w, row.y, val_w, row.h),
                        SMALL_MED,
                        TextAlign::Right,
                        &vcol,
                    );
                }
                cx += w + gap;
            }
            if net_on {
                let remaining = rect.x + rect.w - cx - 4.0;
                if remaining >= 40.0 {
                    let w = (104.0 * scale).min(remaining);
                    let plate = Rect::new(cx, py, w, plate_h);
                    draw_plate(plate);
                    let _metric = motion.map(|m| m.draw(painter, kn, plate));
                    draw_net_stack(
                        painter,
                        &t,
                        Rect::new(
                            plate.x + 6.0,
                            plate.y + 2.0,
                            (plate.w - 12.0).max(16.0),
                            (plate.h - 4.0).max(18.0),
                        ),
                        cfg.net_speed_order,
                        &metrics,
                        cfg.byte_unit,
                        text_buf,
                        false,
                        SMALL,
                    );
                }
            }
        }
    }
}
