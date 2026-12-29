//! Neutral minimalist-grey floating widget (Bar / Overview / Strip / Radial) and
//! taskbar readouts (single / double / grouped card).
//!
//! Styled in crisp shadcn/ui monochrome geometry: pure light/dark cards, 1px
//! hairline dividers, subtle dark-mode inner top highlight, accurate per-metric
//! micro-visuals (desktop sparkline, segmented bars and monochrome rings),
//! with restrained semantic load accents (amber / danger).
//! Zero allocation: draws with `&Painter` primitives and stack buffers only.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::format_rate_unit_into;
use crate::painter::{Painter, Rect, TextAlign};
use crate::pill::{
    PillDisplayConfig, PillMetrics, PillStyle, TaskbarDisplayConfig, TaskbarReadoutMotion,
};
use crate::themes::shared::kit::{NSM_MED, NTITLE, SMALL, alpha};
use crate::themes::shared::widgets::{
    Key, Reading, draw_down_arrow, draw_up_arrow, metric_label, net_pair, reading, shown,
    write_value,
};
use crate::themes::{Theme, ThemeMode, rgb};
use velt_core::{NetSpeedOrder, PillSurface, TaskbarLayoutMode};

pub(crate) fn surface_theme(base: &Theme, surface: PillSurface) -> (Theme, D2D1_COLOR_F, f32) {
    if base.high_contrast {
        return (*base, base.panel, 1.0);
    }
    match surface {
        PillSurface::FollowTheme => {
            let bg = match base.mode {
                ThemeMode::Light => rgb(0xffffff),
                ThemeMode::Dark => rgb(0x161618),
            };
            (*base, bg, 1.0)
        }
        PillSurface::Frosted => {
            let bg = match base.mode {
                ThemeMode::Light => rgb(0xffffff),
                ThemeMode::Dark => rgb(0x161618),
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
            (dark, rgb(0x0b0b0c), 1.0)
        }
    }
}

fn neutral_pill_radius(style: PillStyle) -> f32 {
    match style {
        PillStyle::Compact => 12.0,
        PillStyle::Card => 14.0,
        PillStyle::Micro => 10.0,
        PillStyle::Ring => 14.0,
    }
}

/// Monochrome-first semantic color: neutral ink normally, amber on elevated load, danger on hot.
fn neutral_load_color(t: &Theme, rd: &Reading, normal_alpha: f32) -> D2D1_COLOR_F {
    if rd.hot {
        t.danger
    } else if rd.warn {
        t.amber
    } else {
        alpha(t.ink, normal_alpha)
    }
}

fn neutral_value_color(t: &Theme, rd: &Reading) -> D2D1_COLOR_F {
    if rd.hot {
        t.danger
    } else if rd.warn {
        t.amber
    } else {
        t.text_1
    }
}

/// Neutral elevated card surface: soft shadow + crisp 1px hairline border + subtle top inner highlight in dark mode.
fn draw_neutral_surface(
    p: &Painter,
    t: &Theme,
    rect: Rect,
    radius: f32,
    bg: D2D1_COLOR_F,
    alpha_f: f32,
) {
    let shadow_scale = if t.mode == ThemeMode::Dark {
        0.45
    } else {
        0.22
    };
    p.draw_shadow_rounded_rect(rect, radius, shadow_scale);
    p.fill_rounded_rect(rect, radius, &alpha(bg, alpha_f));
    p.stroke_rounded_rect(rect, radius, 1.0, &t.border);
    if t.mode == ThemeMode::Dark {
        let inset = (radius * 0.85).min(rect.w * 0.25);
        if rect.w > inset * 2.0 + 4.0 {
            p.draw_line(
                rect.x + inset,
                rect.y + 1.0,
                rect.x + rect.w - inset,
                rect.y + 1.0,
                1.0,
                &alpha(rgb(0xffffff), 0.08 * alpha_f),
            );
        }
    }
}

/// Velt four-bar monochrome Mark.
fn draw_mark(p: &Painter, t: &Theme, x: f32, cy: f32, size: f32) {
    let bars = [0.36_f32, 1.0, 0.64, 0.28];
    let bw = (size * 0.14).max(1.6);
    let gap = (size * 0.11).max(1.1);
    for (i, &hf) in bars.iter().enumerate() {
        let bh = (size * 0.92 * hf).max(size * 0.18);
        let bx = x + i as f32 * (bw + gap);
        let by = cy - bh * 0.5;
        let c = if i == 1 { t.ink } else { alpha(t.ink, 0.55) };
        p.fill_rounded_rect(Rect::new(bx, by, bw, bh), bw * 0.5, &c);
    }
}

fn draw_clean_button(
    p: &Painter,
    t: &Theme,
    rect: Rect,
    size_px: f32,
    hover: Option<(f32, f32)>,
    out: Option<&mut Option<Rect>>,
) -> (Rect, bool) {
    let sz = (2.35 * size_px).clamp(24.0, 34.0);
    let r = Rect::new(
        rect.x + rect.w - sz - 5.0,
        rect.y + (rect.h - sz) * 0.5,
        sz,
        sz,
    );
    let hov = hover.is_some_and(|(hx, hy)| r.contains(hx, hy));
    if hov {
        p.fill_rounded_rect(r, 8.0, &alpha(t.ink, 0.08));
        p.stroke_rounded_rect(r, 8.0, 1.0, &t.border);
    }
    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    let s = (r.w.min(r.h) * 0.25).max(4.0);
    let col = if hov { t.ink } else { t.text_2 };
    p.draw_line(
        cx + s * 0.16,
        cy - s * 0.95,
        cx - s * 0.12,
        cy + s * 0.08,
        1.45,
        &col,
    );
    p.draw_line(
        cx - s * 0.54,
        cy + s * 0.02,
        cx + s * 0.44,
        cy + s * 0.30,
        1.55,
        &col,
    );
    p.draw_line(
        cx - s * 0.44,
        cy + s * 0.32,
        cx - s * 0.22,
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
        cx + s * 0.22,
        cy + s * 0.48,
        cx + s * 0.28,
        cy + s * 0.92,
        1.25,
        &col,
    );
    if let Some(slot) = out {
        *slot = Some(r);
    }
    (r, hov)
}

/// Crisp monochrome area sparkline with subtle baseline and terminal live dot.
fn draw_spark(
    p: &Painter,
    t: &Theme,
    r: Rect,
    metrics: &PillMetrics,
    color: D2D1_COLOR_F,
    with_baseline: bool,
) {
    if r.w < 6.0 || r.h < 4.0 {
        return;
    }
    let vals = &metrics.cpu_spark;
    let n = vals.len();
    if n < 2 {
        return;
    }
    if with_baseline {
        let mid_y = (r.y + r.h * 0.5).round() + 0.5;
        p.draw_line(r.x, mid_y, r.x + r.w, mid_y, 1.0, &alpha(t.ink, 0.06));
    }
    let max = vals.iter().copied().fold(25.0_f32, f32::max).max(25.0);
    let fill = alpha(
        color,
        if t.mode == ThemeMode::Dark {
            0.16
        } else {
            0.10
        },
    );
    let pad = 1.5;
    let bot = r.y + r.h - pad;
    let ih = (r.h - pad * 2.0).max(1.0);
    let mut prev: Option<(f32, f32)> = None;
    for (i, &val) in vals.iter().enumerate() {
        let u = i as f32 / (n - 1) as f32;
        let v = (val / max).clamp(0.0, 1.0);
        let x = r.x + u * r.w;
        let y = bot - v * ih;
        if let Some((px, py)) = prev {
            let top = py.min(y);
            p.fill_rect(
                Rect::new(px, top, (x - px).max(0.7), (bot - top).max(0.0)),
                &fill,
            );
            p.draw_line(px, py, x, y, 1.35, &color);
        }
        prev = Some((x, y));
    }
    if let Some((lx, ly)) = prev {
        p.fill_circle(lx, ly, 2.0, &color);
    }
}

/// Ten monochrome segments; each full segment represents ten percent load.
fn draw_micro_equalizer(p: &Painter, t: &Theme, r: Rect, rd: &Reading) {
    if r.w < 10.0 || r.h < 6.0 {
        return;
    }
    const BARS: usize = 10;
    let gap = (r.w / 36.0).clamp(0.45, 1.4);
    let bw = ((r.w - gap * (BARS as f32 - 1.0)) / BARS as f32).min(4.5);
    let total_w = bw * BARS as f32 + gap * (BARS as f32 - 1.0);
    let x0 = r.x + (r.w - total_w) * 0.5;
    let active_col = neutral_load_color(t, rd, 0.78);
    let inactive_col = alpha(
        t.ink,
        if t.mode == ThemeMode::Dark {
            0.14
        } else {
            0.10
        },
    );
    let bh = (r.h * 0.52).max(3.0);
    let by = r.y + (r.h - bh) * 0.5;
    let lit = rd.ratio.clamp(0.0, 1.0) * BARS as f32;
    for i in 0..BARS {
        let bx = x0 + i as f32 * (bw + gap);
        let col = crate::themes::shared::kit::mix(
            inactive_col,
            active_col,
            (lit - i as f32).clamp(0.0, 1.0),
        );
        p.fill_rounded_rect(Rect::new(bx, by, bw, bh), bw * 0.5, &col);
    }
}

fn draw_micro_pill_bar(p: &Painter, t: &Theme, r: Rect, rd: &Reading) {
    let rad = r.h * 0.5;
    let track = alpha(
        t.ink,
        if t.mode == ThemeMode::Dark {
            0.14
        } else {
            0.10
        },
    );
    p.fill_rounded_rect(r, rad, &track);
    let fw = (r.w * rd.ratio.clamp(0.0, 1.0)).max(0.0);
    if fw > 0.5 {
        let col = neutral_load_color(t, rd, 0.82);
        p.fill_rounded_rect(Rect::new(r.x, r.y, fw.max(r.h).min(r.w), r.h), rad, &col);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_net_column(
    p: &Painter,
    t: &Theme,
    r: Rect,
    order: NetSpeedOrder,
    m: &PillMetrics,
    byte_unit: velt_core::ByteUnit,
    buf: &mut String,
) {
    let pairs = net_pair(order, m);
    let row_h = r.h * 0.5;
    for (i, (is_up, bps)) in pairs.iter().enumerate() {
        let y = r.y + i as f32 * row_h;
        // Subtle tonal distinction: upload muted ink, download crisp primary ink
        let acol = if *is_up {
            alpha(t.ink, 0.45)
        } else {
            alpha(t.ink, 0.82)
        };
        if *is_up {
            draw_up_arrow(p, r.x, y + row_h * 0.5, 8.0, acol);
        } else {
            draw_down_arrow(p, r.x, y + row_h * 0.5, 8.0, acol);
        }
        buf.clear();
        let txt = format_rate_unit_into(buf, *bps, byte_unit);
        p.draw_text(
            txt,
            Rect::new(r.x + 11.0, y, (r.w - 11.0).max(10.0), row_h),
            SMALL,
            TextAlign::Left,
            &t.text_1,
        );
    }
}

fn draw_taskbar_hover_plate(p: &Painter, t: &Theme, rect: Rect) {
    let plate = Rect::new(
        rect.x + 1.0,
        rect.y + 2.0,
        (rect.w - 2.0).max(4.0),
        (rect.h - 4.0).max(4.0),
    );
    p.fill_rounded_rect(plate, 6.0, &alpha(t.ink, 0.07));
}

fn draw_taskbar_ticks(p: &Painter, t: &Theme, r: Rect, rd: &Reading) {
    const COUNT: usize = 5;
    let gap = 1.0;
    let width = (r.w - gap * (COUNT - 1) as f32) / COUNT as f32;
    if width < 1.0 {
        return;
    }
    let active = (rd.ratio.clamp(0.0, 1.0) * COUNT as f32).ceil() as usize;
    let track = alpha(
        t.ink,
        if t.mode == ThemeMode::Dark {
            0.21
        } else {
            0.14
        },
    );
    let fill = neutral_load_color(t, rd, 0.83);
    for i in 0..COUNT {
        p.fill_rounded_rect(
            Rect::new(r.x + i as f32 * (width + gap), r.y, width, r.h),
            r.h * 0.5,
            if i < active { &fill } else { &track },
        );
    }
}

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
            let clean_sz = (2.35 * em).clamp(24.0, 34.0);
            let clean_w = clean_sz + 5.0 + 0.45 * em;
            let lead = em + 16.0 + 0.9 * em;
            let has_net = keys[..n].contains(&Key::Net);
            let cell_need = if has_net {
                6.6 * te
            } else if cfg.show_bars {
                6.4 * te
            } else {
                4.4 * te
            };
            let count = n.max(1) as f32;
            let w = lead + count * cell_need + clean_w + 4.0;
            (w.max(180.0), 3.5 * em)
        }
        PillStyle::Card => {
            let rn = n.saturating_sub(1);
            let rows = rn.div_ceil(2) as f32;
            let labels = if cfg.show_labels { 0.9 * em + 2.0 } else { 0.0 };
            let spark = if cfg.show_bars { 3.8 * em } else { 0.0 };
            let h = 0.7 * em + labels + 1.9 * em + 26.0 + spark + rows * 2.9 * em + 4.0;
            ((19.0 * em).max(19.0 * te).max(240.0), h.max(90.0))
        }
        PillStyle::Micro => {
            let mut w = 1.7 * em;
            let mut items = 0usize;
            for &k in &keys[..n] {
                let kw = if k == Key::Net {
                    13.8 * te
                } else {
                    (if cfg.show_labels { 2.3 * te } else { 0.0 })
                        + 2.6 * te
                        + if cfg.show_bars { 1.7 * em } else { 0.0 }
                };
                if items > 0 {
                    w += 0.9 * em;
                }
                w += kw + 0.7 * em;
                items += 1;
            }
            if items == 0 {
                w += 4.0 * em;
            }
            (w.max(120.0), 2.4 * em)
        }
        PillStyle::Ring => {
            let mut picks = 0usize;
            for &k in &keys[..n] {
                if k == Key::Net || k == Key::Disk {
                    continue;
                }
                if picks < 3 {
                    picks += 1;
                }
            }
            if picks == 0 {
                picks = 1;
            }
            let net = keys[..n].contains(&Key::Net);
            let rows_h = (1.1 + picks as f32 * 1.75 + if net { 2.55 } else { 0.0 }) * em;
            let h = (6.4 * em + 2.2 * em).max(rows_h).max(90.0);
            let w = (1.1 + 6.4 + 1.2 + 6.4 + 1.4) * em;
            (w, h)
        }
    }
}

pub(crate) fn taskbar_dimensions(
    cfg: &TaskbarDisplayConfig,
    _has_gpu_sample: bool,
    _has_disk_sample: bool,
) -> (f32, f32) {
    let (keys, n) = shown(cfg.metrics, cfg.metric_order);
    let fs = (cfg.font_scale_pct.clamp(85, 160) as f32) / 100.0;
    let band_h = if fs > 1.0 {
        (36.0 * (1.0 + (fs - 1.0) * 0.45)).round().min(44.0)
    } else {
        36.0
    };
    if cfg.vertical {
        let row_h = (42.0 * fs).clamp(20.0, 48.0);
        let h = 6.0 + n.max(1) as f32 * row_h;
        let has_net = keys[..n].contains(&Key::Net);
        let vw = if has_net { 92.0 * fs } else { 64.0 * fs };
        return (vw.max(48.0), h);
    }
    match cfg.layout_mode {
        TaskbarLayoutMode::CompactSingle => {
            let mut w = 14.0 * fs;
            for (i, &k) in keys[..n].iter().enumerate() {
                if i > 0 {
                    w += 14.0 * fs;
                }
                w += if k == Key::Net { 94.0 * fs } else { 72.0 * fs };
            }
            (w.max(96.0), band_h)
        }
        TaskbarLayoutMode::DualRow => {
            let mut w = 12.0 * fs;
            for (i, &k) in keys[..n].iter().enumerate() {
                if i > 0 {
                    w += 14.0 * fs;
                }
                w += if k == Key::Net { 94.0 * fs } else { 59.0 * fs };
            }
            (w.max(96.0), band_h)
        }
        TaskbarLayoutMode::SplitDual => {
            let non_net = keys[..n].iter().filter(|&&k| k != Key::Net).count();
            let net = keys[..n].contains(&Key::Net);
            let pairs = non_net.div_ceil(2);
            let mut w = 4.0 * fs;
            if pairs > 0 {
                w += pairs as f32 * 114.0 * fs;
            }
            if net {
                w += 108.0 * fs;
            } else {
                w += 4.0;
            }
            (w.max(96.0), band_h)
        }
    }
}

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
    mut clean_btn_out: Option<&mut Option<Rect>>,
    draw_shell: bool,
) {
    let (t, bg, surface_mul) = surface_theme(base_theme, cfg.surface);
    let alpha_f = (cfg.opacity_pct.clamp(20, 100) as f32 / 100.0) * surface_mul;
    let radius = neutral_pill_radius(cfg.style);

    if draw_shell {
        draw_neutral_surface(painter, &t, rect, radius, bg, alpha_f);
    }

    let em = pill_em(cfg);
    let (keys, n) = shown(cfg.metrics, cfg.metric_order);

    match cfg.style {
        PillStyle::Compact => {
            // Bar: Mark | metric cells separated by inset 1px hairlines | clean button.
            // CPU gets monochrome sparkline; non-CPU metrics get 5-bar micro-equalizers.
            let em = (rect.h / 3.5).clamp(9.0, 16.0);
            let h = rect.h;
            let bar = rect;
            let cy = bar.y + h * 0.5;
            let pad_l = em;
            draw_mark(painter, &t, bar.x + pad_l, cy, 15.0);
            let (clean_r, _) =
                draw_clean_button(painter, &t, bar, em, hover, clean_btn_out.as_deref_mut());
            let cells_x = bar.x + pad_l + 16.0 + 0.85 * em;
            let cells_end = clean_r.x - 0.5 * em;
            let count = n.max(1) as f32;
            let avail = (cells_end - cells_x).max(40.0);
            let cell_w = avail / count;
            let mut cx = cells_x;
            for &k in &keys[..n] {
                if cx + 30.0 > cells_end {
                    break;
                }
                let sep_x = cx.round() + 0.5;
                painter.draw_line(
                    sep_x,
                    bar.y + 0.72 * em,
                    sep_x,
                    bar.y + h - 0.72 * em,
                    1.0,
                    &t.border,
                );
                let inner = Rect::new(sep_x + 0.8 * em, bar.y, (cell_w - 1.3 * em).max(20.0), h);
                if k == Key::Net {
                    draw_net_column(
                        painter,
                        &t,
                        Rect::new(inner.x, bar.y + h * 0.14, inner.w.max(20.0), h * 0.72),
                        cfg.net_speed_order,
                        &metrics,
                        cfg.byte_unit,
                        text_buf,
                    );
                } else {
                    let rd = reading(k, &metrics, disp_cpu, disp_mem);
                    let viz_w = if cfg.show_bars {
                        (2.2 * em).min(inner.w * 0.36)
                    } else {
                        0.0
                    };
                    let val_w =
                        (inner.w - if viz_w > 0.0 { viz_w + 0.45 * em } else { 0.0 }).max(20.0);
                    let label_on = cfg.show_labels;
                    let col = neutral_value_color(&t, &rd);
                    if label_on {
                        let top = bar.y + (h - 29.0).max(2.0) * 0.5;
                        painter.draw_text(
                            metric_label(k),
                            Rect::new(inner.x, top, val_w, 13.0),
                            SMALL,
                            TextAlign::Left,
                            &t.text_3,
                        );
                        write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                        painter.draw_text(
                            text_buf.as_str(),
                            Rect::new(inner.x, top + 12.5, val_w, 18.0),
                            NSM_MED,
                            TextAlign::Left,
                            &col,
                        );
                    } else {
                        let top = bar.y + (h - 19.0).max(2.0) * 0.5;
                        write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                        painter.draw_text(
                            text_buf.as_str(),
                            Rect::new(inner.x, top, val_w, 19.0),
                            NSM_MED,
                            TextAlign::Left,
                            &col,
                        );
                    }
                    if viz_w >= 12.0 {
                        let viz_r =
                            Rect::new(inner.x + val_w + 0.45 * em, cy - 0.75 * em, viz_w, 1.5 * em);
                        draw_micro_equalizer(painter, &t, viz_r, &rd);
                    }
                }
                cx += cell_w;
            }
        }
        PillStyle::Card => {
            // Overview: 19em wide shadcn card; Hero CPU + status dot + padded sparkline
            // + pure hairline 2-col grid (zero square corner bleed!).
            let pad_x = 1.15 * em;
            let label_on = cfg.show_labels;
            let header_y = rect.y + 0.72 * em;
            let header_h = if label_on { 0.95 * em + 2.0 } else { 0.0 };
            let value_y = header_y + header_h;
            let value_h = 1.9 * em + 24.0;
            let mut y = value_y + value_h;

            let cpu_rd = reading(Key::Cpu, &metrics, disp_cpu, disp_mem);
            if label_on {
                let status_col = if cpu_rd.hot {
                    t.danger
                } else if cpu_rd.warn {
                    t.amber
                } else {
                    t.ok
                };
                painter.fill_circle(rect.x + pad_x + 3.0, header_y + 7.5, 3.0, &status_col);
                painter.draw_text(
                    crate::themes::shared::kit::tr("CPU 占用", "CPU usage"),
                    Rect::new(
                        rect.x + pad_x + 11.0,
                        header_y,
                        (rect.w - pad_x - 3.2 * em).max(20.0),
                        16.0,
                    ),
                    SMALL,
                    TextAlign::Left,
                    &t.text_3,
                );
            }
            write_value(Key::Cpu, &metrics, disp_cpu, disp_mem, text_buf);
            let col = neutral_value_color(&t, &cpu_rd);
            painter.draw_text(
                text_buf.as_str(),
                Rect::new(
                    rect.x + pad_x,
                    value_y,
                    (rect.w - pad_x - 3.0 * em).max(20.0),
                    30.0,
                ),
                NTITLE,
                TextAlign::Left,
                &col,
            );
            let (_clean_r, _) = draw_clean_button(
                painter,
                &t,
                Rect::new(
                    rect.x + rect.w - 0.6 * em - 2.5 * em - 4.0,
                    header_y,
                    2.5 * em + 4.0,
                    2.5 * em,
                ),
                em,
                hover,
                clean_btn_out,
            );

            let mut rest = [Key::Cpu; velt_core::WIDGET_METRIC_COUNT];
            let mut rn = 0usize;
            for &k in &keys[..n] {
                if k == Key::Cpu {
                    continue;
                }
                rest[rn] = k;
                rn += 1;
            }
            let rows = rn.div_ceil(2);
            let remaining = (rect.y + rect.h - y - 2.0).max(0.0);
            if cfg.show_bars && remaining > 10.0 {
                let min_grid = if rn > 0 {
                    (rows as f32 * 20.0).min(remaining)
                } else {
                    0.0
                };
                let sh = (3.6 * em).min((remaining - min_grid).max(0.0));
                if sh > 6.0 {
                    draw_spark(
                        painter,
                        &t,
                        Rect::new(
                            rect.x + pad_x,
                            y + 1.0,
                            (rect.w - pad_x * 2.0).max(20.0),
                            sh - 4.0,
                        ),
                        &metrics,
                        neutral_load_color(&t, &cpu_rd, 0.78),
                        true,
                    );
                    y += sh;
                }
            }
            if rn > 0 && y + 12.0 <= rect.y + rect.h {
                let avail_h = (rect.y + rect.h - y - 2.0).max(0.0);
                let cell_h = (avail_h / rows.max(1) as f32).clamp(14.0, 2.9 * em);
                // Top horizontal grid hairline
                painter.draw_line(
                    rect.x + 1.0,
                    y.round() + 0.5,
                    rect.x + rect.w - 1.0,
                    y.round() + 0.5,
                    1.0,
                    &t.border,
                );
                for (i, &k) in rest[..rn].iter().enumerate() {
                    let row_idx = i / 2;
                    let wide = rn % 2 == 1 && i == rn - 1;
                    let cx = if wide || i % 2 == 0 {
                        rect.x
                    } else {
                        rect.x + rect.w * 0.5
                    };
                    let cw = if wide { rect.w } else { rect.w * 0.5 };
                    let cy = y + 1.0 + row_idx as f32 * cell_h;
                    let cr = Rect::new(cx, cy, cw, cell_h - 1.0);
                    if cr.y + 8.0 > rect.y + rect.h + 1.0 {
                        break;
                    }
                    // Horizontal row separator between rows
                    if row_idx > 0 && (wide || i % 2 == 0) {
                        let ry = cy.round() - 0.5;
                        painter.draw_line(
                            rect.x + 1.0,
                            ry,
                            rect.x + rect.w - 1.0,
                            ry,
                            1.0,
                            &t.border,
                        );
                    }
                    // Vertical center divider for 2-column rows
                    if !wide && i % 2 == 1 {
                        let vx = (rect.x + rect.w * 0.5).round() + 0.5;
                        painter.draw_line(
                            vx,
                            cy,
                            vx,
                            (cy + cr.h).min(rect.y + rect.h - 2.0),
                            1.0,
                            &t.border,
                        );
                    }
                    let pad = 1.05 * em;
                    let inner_x = cr.x + pad;
                    let inner_w = (cr.w - pad * 2.0).max(20.0);
                    if k == Key::Net {
                        draw_net_column(
                            painter,
                            &t,
                            Rect::new(inner_x, cr.y + 2.0, inner_w, (cr.h - 4.0).max(14.0)),
                            cfg.net_speed_order,
                            &metrics,
                            cfg.byte_unit,
                            text_buf,
                        );
                    } else {
                        let rd = reading(k, &metrics, disp_cpu, disp_mem);
                        let bar_space = if cfg.show_bars && cr.h >= 24.0 {
                            5.0
                        } else {
                            0.0
                        };
                        let text_h = cr.h - bar_space;
                        let label_w = if label_on {
                            let lw = painter.measure_text_width(metric_label(k), SMALL);
                            painter.draw_text(
                                metric_label(k),
                                Rect::new(inner_x, cr.y, lw + 2.0, text_h),
                                SMALL,
                                TextAlign::Left,
                                &t.text_3,
                            );
                            lw + 6.0
                        } else {
                            0.0
                        };
                        write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                        let col = neutral_value_color(&t, &rd);
                        painter.draw_text(
                            text_buf.as_str(),
                            Rect::new(
                                inner_x + label_w,
                                cr.y,
                                (inner_w - label_w).max(20.0),
                                text_h,
                            ),
                            NSM_MED,
                            TextAlign::Right,
                            &col,
                        );
                        if cfg.show_bars && cr.h >= 24.0 {
                            let bar = Rect::new(inner_x, cr.y + cr.h - 5.5, inner_w, 2.0);
                            draw_micro_pill_bar(painter, &t, bar, &rd);
                        }
                    }
                }
            }
        }
        PillStyle::Micro => {
            // Strip: balanced padding, centered hairline separators, crisp capsule micro-bar.
            let h = rect.h.min(2.4 * em).max(18.0);
            let strip = Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, rect.w, h);
            let mut cx = strip.x + 0.85 * em;
            let end_x = strip.x + strip.w - 0.65 * em;
            for (idx, &k) in keys[..n].iter().enumerate() {
                if cx + 22.0 > end_x {
                    break;
                }
                if idx > 0 {
                    let sx = cx.round() + 0.5;
                    painter.draw_line(
                        sx,
                        strip.y + 0.48 * em,
                        sx,
                        strip.y + h - 0.48 * em,
                        1.0,
                        &t.border,
                    );
                    cx += 0.85 * em;
                }
                if k == Key::Net {
                    let pairs = net_pair(cfg.net_speed_order, &metrics);
                    let mut x = cx;
                    for (is_up, bps) in pairs {
                        let acol = if is_up {
                            alpha(t.ink, 0.45)
                        } else {
                            alpha(t.ink, 0.82)
                        };
                        if is_up {
                            draw_up_arrow(painter, x, strip.y + h * 0.5, 8.0, acol);
                        } else {
                            draw_down_arrow(painter, x, strip.y + h * 0.5, 8.0, acol);
                        }
                        x += 0.92 * em;
                        text_buf.clear();
                        let txt = format_rate_unit_into(text_buf, bps, cfg.byte_unit);
                        painter.draw_text(
                            txt,
                            Rect::new(x, strip.y, (end_x - x).max(12.0), strip.h),
                            SMALL,
                            TextAlign::Left,
                            &t.text_1,
                        );
                        x += painter.measure_text_width(txt, SMALL) + 0.75 * em;
                        cx = x;
                    }
                    cx += 0.3 * em;
                    continue;
                }
                if cfg.show_labels {
                    let lw = painter.measure_text_width(metric_label(k), SMALL);
                    painter.draw_text(
                        metric_label(k),
                        Rect::new(cx, strip.y, lw + 2.0, strip.h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_3,
                    );
                    cx += lw + 0.45 * em;
                }
                let rd = reading(k, &metrics, disp_cpu, disp_mem);
                write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                let vw = painter
                    .measure_text_width(text_buf.as_str(), NSM_MED)
                    .max(2.0 * em);
                let col = neutral_value_color(&t, &rd);
                painter.draw_text(
                    text_buf.as_str(),
                    Rect::new(cx, strip.y, (vw + 2.0).min((end_x - cx).max(8.0)), strip.h),
                    NSM_MED,
                    TextAlign::Left,
                    &col,
                );
                cx += vw + 0.45 * em;
                if cfg.show_bars && cx + 1.4 * em <= end_x {
                    let track = Rect::new(cx, strip.y + (h - 3.5) * 0.5, 1.65 * em, 3.5);
                    draw_micro_pill_bar(painter, &t, track, &rd);
                    cx += 1.65 * em;
                }
                cx += 0.75 * em;
            }
        }
        PillStyle::Ring => {
            // Radial: concentric monochrome rings (up to 3) + subtle center dot + vertically centered legend.
            let mut picks = [Key::Cpu; 3];
            let mut pn = 0usize;
            for &k in &keys[..n] {
                if k == Key::Net || k == Key::Disk {
                    continue;
                }
                if pn < 3 {
                    picks[pn] = k;
                    pn += 1;
                }
            }
            if pn == 0 {
                picks[0] = Key::Cpu;
                pn = 1;
            }
            let shade = [0.92_f32, 0.56, 0.28];
            let diam = 6.4 * em;
            let pad = 1.1 * em;
            let cx = rect.x + pad + diam * 0.5;
            let cy = rect.y + rect.h * 0.5;
            let track_a = if t.mode == ThemeMode::Dark {
                0.11
            } else {
                0.08
            };
            for (i, &k) in picks[..pn].iter().enumerate() {
                let rv = 45.0 - i as f32 * 13.0;
                let rpx = rv / 100.0 * diam;
                let stroke = 9.5 / 100.0 * diam;
                let rd = reading(k, &metrics, disp_cpu, disp_mem);
                let base = alpha(t.ink, track_a);
                let fg = neutral_load_color(&t, &rd, shade[i]);
                painter.draw_ring_progress(cx, cy, rpx, stroke, rd.ratio * 100.0, base, fg);
            }
            // Subtle center hub dot
            painter.fill_circle(cx, cy, 2.5, &alpha(t.ink, 0.20));

            let has_net = keys[..n].contains(&Key::Net);
            let legend_x = rect.x + pad + diam + 1.2 * em;
            let legend_w = (rect.x + rect.w - 1.3 * em - legend_x).max(60.0);
            let row_h = 1.4 * em;
            let row_gap = 0.35 * em;
            let total_legend_h = pn as f32 * row_h
                + (pn.saturating_sub(1)) as f32 * row_gap
                + if has_net { 0.6 * em + 2.0 * em } else { 0.0 };
            let mut ly = rect.y + (rect.h - total_legend_h).max(0.8 * em) * 0.5;

            for (i, &k) in picks[..pn].iter().enumerate() {
                let rd = reading(k, &metrics, disp_cpu, disp_mem);
                let dot_col = neutral_load_color(&t, &rd, shade[i]);
                painter.fill_circle(legend_x + 3.5, ly + row_h * 0.5, 3.5, &dot_col);
                let mut lx = legend_x + 12.0;
                if cfg.show_labels {
                    let lw = painter.measure_text_width(metric_label(k), SMALL);
                    painter.draw_text(
                        metric_label(k),
                        Rect::new(lx, ly, lw + 2.0, row_h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_3,
                    );
                    lx += lw + 0.45 * em;
                }
                write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                let col = neutral_value_color(&t, &rd);
                painter.draw_text(
                    text_buf.as_str(),
                    Rect::new(lx, ly, (legend_x + legend_w - lx).max(20.0), row_h),
                    NSM_MED,
                    TextAlign::Right,
                    &col,
                );
                ly += row_h + row_gap;
            }
            if has_net {
                let sy = (ly + 0.1 * em).round() + 0.5;
                painter.draw_line(legend_x, sy, legend_x + legend_w, sy, 1.0, &t.border);
                ly += 0.5 * em;
                draw_net_column(
                    painter,
                    &t,
                    Rect::new(legend_x, ly, legend_w, 2.0 * em),
                    cfg.net_speed_order,
                    &metrics,
                    cfg.byte_unit,
                    text_buf,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_taskbar_vertical(
    p: &Painter,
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
        draw_taskbar_hover_plate(p, t, rect);
    }
    let n = keys.len();
    let row_h = ((rect.h - 6.0) / n.max(1) as f32).clamp(16.0, 48.0);
    let mut y = rect.y + (rect.h - row_h * n as f32).max(0.0) * 0.5;
    for (i, &k) in keys.iter().enumerate() {
        if i > 0 {
            let _chrome = motion.and_then(|m| m.chrome(p, rect));
            p.draw_line(
                rect.x + 8.0,
                y.round() + 0.5,
                rect.x + rect.w - 8.0,
                y.round() + 0.5,
                1.0,
                &alpha(t.ink, 0.10),
            );
        }
        let row = Rect::new(rect.x, y, rect.w, row_h);
        let _metric = motion.map(|m| m.draw(p, i, row));
        if k == Key::Net {
            draw_net_column(
                p,
                t,
                Rect::new(
                    row.x + 4.0,
                    row.y + 2.0,
                    (row.w - 8.0).max(16.0),
                    (row.h - 4.0).max(16.0),
                ),
                cfg.net_speed_order,
                &metrics,
                cfg.byte_unit,
                text_buf,
            );
        } else {
            let rd = reading(k, &metrics, disp_cpu, disp_mem);
            write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
            let vcol = neutral_value_color(t, &rd);
            let bar_h = 2.5_f32;
            let text_h = (row.h - bar_h - 3.5).max(8.0);
            let cx = row.x + 8.0;
            let label = metric_label(k);
            let lw = p.measure_text_width(label, SMALL);
            if cfg.show_labels && row.h >= 22.0 {
                p.draw_text(
                    label,
                    Rect::new(cx, row.y, (row.w - 16.0).min(lw + 2.0), text_h),
                    SMALL,
                    TextAlign::Left,
                    &t.text_2,
                );
                let vw = p.measure_text_width(text_buf.as_str(), NSM_MED);
                p.draw_text(
                    text_buf.as_str(),
                    Rect::new(row.x + row.w - 8.0 - vw, row.y, vw + 2.0, text_h),
                    NSM_MED,
                    TextAlign::Right,
                    &vcol,
                );
            } else {
                p.draw_text(
                    text_buf.as_str(),
                    Rect::new(cx, row.y, row.w - 16.0, text_h),
                    NSM_MED,
                    TextAlign::Center,
                    &vcol,
                );
            }
            if row.h >= 20.0 {
                let track = Rect::new(
                    cx,
                    row.y + row.h - bar_h - 2.0,
                    (row.w - 16.0).max(8.0),
                    bar_h,
                );
                draw_micro_pill_bar(p, t, track, &rd);
            }
        }
        y += row_h;
    }
}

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
    let scale = (cfg.font_scale_pct as f32 / 100.0).clamp(0.85, 1.6);
    let cy = rect.y + rect.h * 0.5;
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

    match cfg.layout_mode {
        TaskbarLayoutMode::CompactSingle => {
            if hovered {
                draw_taskbar_hover_plate(painter, &t, rect);
            }
            let mut cx = rect.x + 6.0 * scale;
            for (idx, &k) in keys[..n].iter().enumerate() {
                if cx + 24.0 > rect.x + rect.w - 2.0 {
                    break;
                }
                if idx > 0 {
                    let _chrome = motion.and_then(|m| m.chrome(painter, rect));
                    let sep_x = cx.round() + 0.5;
                    painter.draw_line(
                        sep_x,
                        cy - 7.0 * scale,
                        sep_x,
                        cy + 7.0 * scale,
                        1.0,
                        &alpha(t.ink, 0.14),
                    );
                    cx += 10.0 * scale;
                } else {
                    cx += 2.0 * scale;
                }
                if k == Key::Net {
                    let w = (92.0 * scale).min(rect.x + rect.w - cx - 2.0);
                    if w > 24.0 {
                        let slot = Rect::new(cx, rect.y + 2.0, w, (rect.h - 4.0).max(20.0));
                        let _metric = motion.map(|m| m.draw(painter, idx, slot));
                        draw_net_column(
                            painter,
                            &t,
                            slot,
                            cfg.net_speed_order,
                            &metrics,
                            cfg.byte_unit,
                            text_buf,
                        );
                    }
                    cx += w + 4.0 * scale;
                    continue;
                }
                let rd = reading(k, &metrics, disp_cpu, disp_mem);
                let lbl = metric_label(k);
                let lw = if cfg.show_labels {
                    painter.measure_text_width(lbl, SMALL)
                } else {
                    0.0
                };
                let value_x = cx
                    + if cfg.show_labels {
                        lw + 5.0 * scale
                    } else {
                        0.0
                    };
                write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                let vw = painter
                    .measure_text_width(text_buf.as_str(), NSM_MED)
                    .max(24.0);
                let end = value_x + vw + 2.0;
                if end > rect.x + rect.w {
                    break;
                }
                let slot = Rect::new(cx, rect.y, end - cx, rect.h);
                let _metric = motion.map(|m| m.draw(painter, idx, slot));
                if cfg.show_labels {
                    painter.draw_text(
                        lbl,
                        Rect::new(cx, rect.y, lw + 2.0, rect.h),
                        SMALL,
                        TextAlign::Left,
                        &t.text_2,
                    );
                }
                painter.draw_text(
                    text_buf.as_str(),
                    Rect::new(value_x, rect.y, vw + 2.0, rect.h),
                    NSM_MED,
                    TextAlign::Left,
                    &neutral_value_color(&t, &rd),
                );
                cx = value_x + vw + 4.0 * scale;
            }
        }
        TaskbarLayoutMode::DualRow => {
            if hovered {
                draw_taskbar_hover_plate(painter, &t, rect);
            }
            let mut cx = rect.x + 6.0 * scale;
            let col_w = 59.0 * scale;
            let gap = 14.0 * scale;
            for (idx, &k) in keys[..n].iter().enumerate() {
                let width = if k == Key::Net { 94.0 * scale } else { col_w };
                if cx + width > rect.x + rect.w + 0.5 {
                    break;
                }
                if idx > 0 {
                    let _chrome = motion.and_then(|m| m.chrome(painter, rect));
                    let x = (cx - gap * 0.5).round() + 0.5;
                    painter.draw_line(x, rect.y + 6.0, x, rect.y + rect.h - 6.0, 1.0, &t.border);
                }
                let _metric =
                    motion.map(|m| m.draw(painter, idx, Rect::new(cx, rect.y, width, rect.h)));
                if k == Key::Net {
                    let w = (92.0 * scale).min(rect.x + rect.w - cx - 2.0);
                    if w > 24.0 {
                        draw_net_column(
                            painter,
                            &t,
                            Rect::new(cx, rect.y + 2.0, w, (rect.h - 4.0).max(20.0)),
                            cfg.net_speed_order,
                            &metrics,
                            cfg.byte_unit,
                            text_buf,
                        );
                    }
                    cx += width + gap;
                    continue;
                }
                let rd = reading(k, &metrics, disp_cpu, disp_mem);
                write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                let col = neutral_value_color(&t, &rd);
                let row_h = (rect.h - 4.0) * 0.5;
                let value = if cfg.show_labels {
                    painter.draw_text(
                        metric_label(k),
                        Rect::new(cx, cy - row_h, col_w, row_h),
                        SMALL,
                        TextAlign::Center,
                        &t.text_2,
                    );
                    Rect::new(cx, cy, col_w, row_h)
                } else {
                    Rect::new(cx, rect.y, col_w, rect.h)
                };
                painter.draw_text(text_buf.as_str(), value, NSM_MED, TextAlign::Center, &col);
                cx += col_w + gap;
            }
        }
        _ => {
            // Paired rows separated by hairlines, with no solid plate on the taskbar.
            let card_h = (34.0 * scale).min(rect.h - 2.0).max(rect.h.min(26.0));
            let card = Rect::new(rect.x, rect.y + (rect.h - card_h) * 0.5, rect.w, card_h);
            if hovered {
                draw_taskbar_hover_plate(painter, &t, rect);
            }

            let mut rest = [Key::Cpu; velt_core::WIDGET_METRIC_COUNT];
            let mut rn = 0usize;
            let has_net = keys[..n].contains(&Key::Net);
            for &k in &keys[..n] {
                if k != Key::Net {
                    rest[rn] = k;
                    rn += 1;
                }
            }
            let pairs = rn.div_ceil(2);
            let mut cx = card.x;
            let net_w = if has_net { 104.0 * scale } else { 0.0 };
            let cell_w = ((card.w - net_w).max(40.0) / pairs.max(1) as f32).max(40.0);
            let pad_x = 8.0 * scale;
            for p in 0..pairs {
                if cx >= card.x + card.w - net_w {
                    break;
                }
                if p > 0 {
                    let _chrome = motion.and_then(|m| m.chrome(painter, rect));
                    let sx = cx.round() + 0.5;
                    painter.draw_line(sx, card.y + 5.0, sx, card.y + card.h - 5.0, 1.0, &t.border);
                }
                let inner_x = cx + pad_x;
                let inner_w = (cell_w - pad_x * 2.0).max(20.0);
                let row_h = (card.h - 2.0) * 0.5;
                for r in 0..2 {
                    let idx = p * 2 + r;
                    if idx >= rn {
                        break;
                    }
                    let k = rest[idx];
                    let rd = reading(k, &metrics, disp_cpu, disp_mem);
                    let row = Rect::new(inner_x, card.y + 1.0 + r as f32 * row_h, inner_w, row_h);
                    let _metric = motion.map(|m| m.draw(painter, idx, row));
                    write_value(k, &metrics, disp_cpu, disp_mem, text_buf);
                    let vw = (painter
                        .measure_text_width(text_buf.as_str(), NSM_MED)
                        .ceil()
                        + 2.0)
                        .min(row.w);
                    let value_x = row.x + row.w - vw;
                    let tick_x = if cfg.show_labels {
                        let label = metric_label(k);
                        let width = (painter.measure_text_width(label, SMALL).ceil() + 2.0)
                            .min((row.w - vw - 4.0).max(0.0));
                        painter.draw_text(
                            label,
                            Rect::new(row.x, row.y, width, row.h),
                            SMALL,
                            TextAlign::Left,
                            &t.text_2,
                        );
                        row.x + width + 4.0
                    } else {
                        row.x
                    };
                    let tick_w = (value_x - tick_x - 5.0).min(27.0 * scale);
                    draw_taskbar_ticks(
                        painter,
                        &t,
                        Rect::new(tick_x, row.y + row.h * 0.5 - 1.5, tick_w, 3.0),
                        &rd,
                    );
                    let col = neutral_value_color(&t, &rd);
                    painter.draw_text(
                        text_buf.as_str(),
                        Rect::new(value_x, row.y, vw, row.h),
                        NSM_MED,
                        TextAlign::Right,
                        &col,
                    );
                }
                cx += cell_w;
            }
            if has_net {
                if cx > card.x {
                    let _chrome = motion.and_then(|m| m.chrome(painter, rect));
                    let sx = cx.round() + 0.5;
                    painter.draw_line(sx, card.y + 5.0, sx, card.y + card.h - 5.0, 1.0, &t.border);
                }
                let _metric = motion.map(|m| {
                    m.draw(
                        painter,
                        rn,
                        Rect::new(cx, card.y, (card.x + card.w - cx).max(0.0), card.h),
                    )
                });
                draw_net_column(
                    painter,
                    &t,
                    Rect::new(
                        cx + 7.0 * scale,
                        card.y + 2.0,
                        (card.x + card.w - cx - 10.0 * scale).max(20.0),
                        (card.h - 4.0).max(18.0),
                    ),
                    cfg.net_speed_order,
                    &metrics,
                    cfg.byte_unit,
                    text_buf,
                );
            }
        }
    }
}
