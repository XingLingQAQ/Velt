//! Fluent / WinUI 3 drawing kit: shared surfaces and controls used by every
//! Fluent page. All state is `Copy`; no heap allocation on the hot path.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::painter::{FontStyle, Rect, SidebarIcon, TextAlign, UiGlyph};
use crate::themes::ThemeStyle;
use crate::themes::shared::tokens::{RADIUS_MD, RADIUS_XL};
use crate::{UiAction, VeltUi};

pub const BASE: FontStyle = FontStyle::FluentBase;
pub const BASE_MED: FontStyle = FontStyle::FluentBaseMed;
pub const BASE_SEMI: FontStyle = FontStyle::FluentBaseSemi;
pub const SMALL: FontStyle = FontStyle::FluentSmall;
pub const SMALL_MED: FontStyle = FontStyle::FluentSmallMed;
pub const SECTION: FontStyle = FontStyle::FluentSection;
pub const TITLE: FontStyle = FontStyle::FluentTitle;
#[cfg(feature = "theme-fluent")]
pub const KPI: FontStyle = FontStyle::KpiValue;

/// Neutral compact text styles (13px) and 24px page title.
pub const NSM: FontStyle = FontStyle::NeutralSm;
pub const NSM_MED: FontStyle = FontStyle::NeutralSmMed;
#[cfg(feature = "theme-neutral")]
pub const NSM_SEMI: FontStyle = FontStyle::NeutralSmSemi;
pub const NTITLE: FontStyle = FontStyle::NeutralTitle;

#[inline]
pub fn is_neutral(ui: &VeltUi) -> bool {
    ui.theme.style() == ThemeStyle::Neutral
}

#[inline]
fn neutral_card_radius(_ui: &VeltUi) -> f32 {
    12.0_f32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Icon {
    Sidebar(SidebarIcon),
    Glyph(UiGlyph),
    Nav,
    Plus,
    Minus,
    Close,
    Maximize,
    Restore,
    Search,
    Dots,
    ChevronDown,
    ChevronRight,
    ChevronUp,
    Moon,
    Sun,
    Pin,
    Globe,
    Lock,
    ArrowUp,
    ArrowDown,
    Download,
    Restart,
    Delete,
    Play,
    Stop,
    Check,
    Info,
}

/// Fixed-size UTF-8 formatting sink for zero-allocation hot-frame text.
pub struct StackFmt<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackFmt<N> {
    pub const fn new() -> Self {
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    #[cfg_attr(not(feature = "theme-neutral"), allow(dead_code))]
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

impl<const N: usize> std::fmt::Write for StackFmt<N> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let b = s.as_bytes();
        let n = b.len().min(N.saturating_sub(self.len));
        self.buf[self.len..self.len + n].copy_from_slice(&b[..n]);
        self.len += n;
        Ok(())
    }
}

/// Bilingual static label, mirroring the prototype's `t(zh, en)` helper.
#[inline]
pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    velt_core::i18n::choose(zh, en)
}

#[inline]
pub fn is_en() -> bool {
    velt_core::i18n::is_en()
}

#[inline]
pub fn alpha(mut c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    c.a = a;
    c
}

#[inline]
pub fn alpha_mul(mut c: D2D1_COLOR_F, k: f32) -> D2D1_COLOR_F {
    c.a *= k;
    c
}

/// sRGB channel mix matching CSS `color-mix(in srgb, a p%, b)`.
#[inline]
pub fn mix(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

#[inline]
pub fn hovered(ui: &VeltUi, r: Rect) -> bool {
    !ui.any_overlay_open() && !ui.col_menu_open && r.contains(ui.hover_pos.0, ui.hover_pos.1)
}

pub fn paint_mica(ui: &VeltUi) {
    let t = ui.theme;
    let full = Rect::new(0.0, 0.0, ui.width, ui.height);
    ui.painter.fill_rect(full, &t.sky);
    if is_neutral(ui) || t.high_contrast {
        return;
    }
    {
        ui.painter.fill_radial_glow(
            0.0,
            0.0,
            (ui.width * 0.60).max(1.0),
            (ui.height * 0.70).max(1.0),
            &t.mica_a,
            0.70,
        );
        ui.painter.fill_radial_glow(
            ui.width,
            0.0,
            (ui.width * 0.55).max(1.0),
            (ui.height * 0.60).max(1.0),
            &t.mica_b,
            0.70,
        );
    }
}

pub fn card(ui: &VeltUi, r: Rect) {
    #[cfg(test)]
    if ui.active_tab == crate::ActiveTab::Settings && ui.is_fluent() {
        ui.settings_row_bounds.borrow_mut().push(r);
    }
    let t = ui.theme;
    let radius = if is_neutral(ui) {
        neutral_card_radius(ui)
    } else {
        RADIUS_XL
    };
    ui.painter.fill_rounded_rect(r, radius, &t.card);
    ui.painter.stroke_rounded_rect(r, radius, 1.0, &t.card_line);
}

pub fn card_fill(ui: &VeltUi, r: Rect, radius: f32) -> D2D1_COLOR_F {
    let t = ui.theme;
    let radius = if is_neutral(ui) {
        neutral_card_radius(ui)
    } else {
        radius
    };
    ui.painter.fill_rounded_rect(r, radius, &t.card);
    ui.painter.stroke_rounded_rect(r, radius, 1.0, &t.card_line);
    t.card
}

/// Crosshair icon used by the "pick window to locate process" title-bar tool.
pub(crate) fn draw_crosshair_icon(p: &crate::painter::Painter, r: Rect, color: D2D1_COLOR_F) {
    let cx = (r.x + r.w * 0.5).round();
    let cy = (r.y + r.h * 0.5).round();
    let s = r.w.min(r.h);
    // Match the optical diameter of the other 16px titlebar glyphs (~11–12px).
    let k = (s / 20.0).max(0.7);
    let lw = (s * 0.085).clamp(1.1, 1.7);
    p.stroke_circle(cx, cy, 4.4 * k, lw, &color);
    p.draw_line(cx - 7.4 * k, cy, cx - 3.0 * k, cy, lw, &color);
    p.draw_line(cx + 3.0 * k, cy, cx + 7.4 * k, cy, lw, &color);
    p.draw_line(cx, cy - 7.4 * k, cx, cy - 3.0 * k, lw, &color);
    p.draw_line(cx, cy + 3.0 * k, cx, cy + 7.4 * k, lw, &color);
    p.fill_circle(cx, cy, 1.5 * k, &color);
}

/// Pushpin icon for always-on-top. `pinned` tilts the silhouette slightly.
pub(crate) fn draw_pin_icon(
    p: &crate::painter::Painter,
    r: Rect,
    color: D2D1_COLOR_F,
    pinned: bool,
) {
    let cx = (r.x + r.w * 0.5).round();
    let cy = (r.y + r.h * 0.5).round();
    let s = r.w.min(r.h);
    // Keep the pin silhouette the same optical weight as the plus/crosshair.
    let k = (s / 17.5).max(0.7);
    let lw = (s * 0.085).clamp(1.1, 1.7);
    let segments: &[[f32; 5]] = if pinned {
        &[
            [-4.0, -5.5, 4.0, -5.5, 1.05],
            [-2.5, -5.5, -3.0, -0.5, 0.95],
            [2.5, -5.5, 3.0, -0.5, 0.95],
            [-5.0, -0.5, 5.0, -0.5, 1.05],
            [0.0, -0.5, 0.0, 6.5, 1.1],
        ]
    } else {
        &[
            [-0.5, -6.0, 5.0, -0.5, 1.0],
            [-1.5, -4.5, -4.0, -0.5, 0.9],
            [3.5, 0.5, -0.5, 3.0, 0.9],
            [-5.5, -1.5, 0.5, 4.5, 1.0],
            [-2.5, 1.5, -6.5, 5.5, 1.05],
        ]
    };
    for &[x0, y0, x1, y1, w] in segments {
        p.draw_line(
            cx + x0 * k,
            cy + y0 * k,
            cx + x1 * k,
            cy + y1 * k,
            lw * w,
            &color,
        );
    }
}

pub fn draw_icon(ui: &VeltUi, icon: Icon, r: Rect, color: D2D1_COLOR_F) {
    let p = &ui.painter;
    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    let s = r.w.min(r.h);
    let lw = (s * 0.085).clamp(1.1, 1.7);
    match icon {
        Icon::Sidebar(sb) => {
            p.draw_sidebar_icon(sb, r, color);
        }
        Icon::Glyph(g) => {
            p.draw_ui_glyph(g, r, color);
        }
        Icon::Nav => {
            for (i, w) in [0.58_f32, 0.40, 0.58].into_iter().enumerate() {
                let y = cy - s * 0.20 + i as f32 * s * 0.20;
                p.draw_line(cx - s * 0.30, y, cx - s * 0.30 + s * w, y, lw, &color);
            }
        }
        Icon::Plus => {
            // Optically match the 16px titlebar glyph family (~11–12px span).
            let d = s * 0.35;
            p.draw_line(cx - d, cy, cx + d, cy, lw, &color);
            p.draw_line(cx, cy - d, cx, cy + d, lw, &color);
        }
        Icon::Minus => {
            let d = s * 0.24;
            p.draw_line(cx - d, cy, cx + d, cy, lw, &color);
        }
        Icon::Close => {
            let d = s * 0.20;
            p.draw_line(cx - d, cy - d, cx + d, cy + d, lw, &color);
            p.draw_line(cx + d, cy - d, cx - d, cy + d, lw, &color);
        }
        Icon::Maximize => {
            let d = s * 0.22;
            p.stroke_rounded_rect(Rect::new(cx - d, cy - d, d * 2.0, d * 2.0), 1.2, lw, &color);
        }
        Icon::Restore => {
            let d = s * 0.22;
            p.stroke_rounded_rect(
                Rect::new(cx - d, cy - d * 0.4, d * 1.6, d * 1.4),
                1.2,
                lw,
                &color,
            );
            p.stroke_rounded_rect(
                Rect::new(cx - d * 0.5, cy - d, d * 1.4, d * 1.2),
                1.2,
                lw,
                &color,
            );
        }
        Icon::Search => {
            let d = s * 0.17;
            p.stroke_circle(cx - s * 0.05, cy - s * 0.05, d, lw, &color);
            p.draw_line(
                cx + d * 0.65,
                cy + d * 0.65,
                cx + s * 0.28,
                cy + s * 0.28,
                lw,
                &color,
            );
        }
        Icon::Dots => {
            for i in -1..=1 {
                p.fill_circle(cx + i as f32 * s * 0.24, cy, lw * 0.95, &color);
            }
        }
        Icon::ChevronDown => {
            let d = s * 0.18;
            p.draw_line(cx - d, cy - d * 0.5, cx, cy + d * 0.5, lw, &color);
            p.draw_line(cx, cy + d * 0.5, cx + d, cy - d * 0.5, lw, &color);
        }
        Icon::ChevronUp => {
            let d = s * 0.18;
            p.draw_line(cx - d, cy + d * 0.5, cx, cy - d * 0.5, lw, &color);
            p.draw_line(cx, cy - d * 0.5, cx + d, cy + d * 0.5, lw, &color);
        }
        Icon::ChevronRight => {
            let d = s * 0.18;
            p.draw_line(cx - d * 0.5, cy - d, cx + d * 0.5, cy, lw, &color);
            p.draw_line(cx + d * 0.5, cy, cx - d * 0.5, cy + d, lw, &color);
        }
        Icon::Moon => {
            let pts: [(f32, f32); 15] = [
                (0.5, -5.4),
                (-2.3, -4.9),
                (-4.5, -3.1),
                (-5.4, -0.4),
                (-4.9, 2.5),
                (-3.0, 4.6),
                (-0.2, 5.4),
                (2.6, 4.8),
                (4.7, 3.0),
                (5.3, 1.5),
                (3.1, 2.2),
                (0.8, 1.5),
                (-0.8, -0.3),
                (-1.1, -2.6),
                (0.5, -5.4),
            ];
            let k = s / 14.5;
            for seg in pts.windows(2) {
                p.draw_line(
                    cx + seg[0].0 * k,
                    cy + seg[0].1 * k,
                    cx + seg[1].0 * k,
                    cy + seg[1].1 * k,
                    lw,
                    &color,
                );
            }
        }
        Icon::Sun => {
            p.stroke_circle(cx, cy, s * 0.18, lw, &color);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (sn, cs) = a.sin_cos();
                p.draw_line(
                    cx + cs * s * 0.25,
                    cy + sn * s * 0.25,
                    cx + cs * s * 0.36,
                    cy + sn * s * 0.36,
                    lw,
                    &color,
                );
            }
        }
        Icon::Pin => {
            let d = s * 0.22;
            p.draw_line(cx - d * 0.3, cy - d, cx + d * 0.7, cy, lw, &color);
            p.draw_line(cx - d * 0.9, cy - d * 0.2, cx, cy + d * 0.7, lw, &color);
            p.draw_line(cx, cy, cx - d * 0.7, cy + d * 0.9, lw, &color);
        }
        Icon::Globe => {
            p.stroke_circle(cx, cy, s * 0.30, lw, &color);
            p.draw_line(cx - s * 0.30, cy, cx + s * 0.30, cy, lw, &color);
            p.stroke_circle(cx, cy, s * 0.30, lw, &color);
            p.draw_line(
                cx - s * 0.15,
                cy - s * 0.26,
                cx - s * 0.15,
                cy + s * 0.26,
                lw * 0.8,
                &color,
            );
            p.draw_line(
                cx + s * 0.15,
                cy - s * 0.26,
                cx + s * 0.15,
                cy + s * 0.26,
                lw * 0.8,
                &color,
            );
        }
        Icon::Lock => {
            p.stroke_rounded_rect(
                Rect::new(cx - s * 0.24, cy - s * 0.04, s * 0.48, s * 0.34),
                1.5,
                lw,
                &color,
            );
            p.stroke_circle(cx, cy - s * 0.10, s * 0.17, lw, &color);
        }
        Icon::ArrowUp => {
            let d = s * 0.20;
            p.draw_line(cx, cy + d, cx, cy - d, lw, &color);
            p.draw_line(cx - d * 0.6, cy - d * 0.4, cx, cy - d, lw, &color);
            p.draw_line(cx, cy - d, cx + d * 0.6, cy - d * 0.4, lw, &color);
        }
        Icon::ArrowDown => {
            let d = s * 0.20;
            p.draw_line(cx, cy - d, cx, cy + d, lw, &color);
            p.draw_line(cx - d * 0.6, cy + d * 0.4, cx, cy + d, lw, &color);
            p.draw_line(cx, cy + d, cx + d * 0.6, cy + d * 0.4, lw, &color);
        }
        Icon::Download => {
            let d = s * 0.22;
            p.draw_line(cx, cy - d, cx, cy + d * 0.5, lw, &color);
            p.draw_line(cx - d * 0.55, cy, cx, cy + d * 0.5, lw, &color);
            p.draw_line(cx, cy + d * 0.5, cx + d * 0.55, cy, lw, &color);
            p.draw_line(cx - d, cy + d, cx + d, cy + d, lw, &color);
        }
        Icon::Restart => {
            let rr = s * 0.26;
            let mut prev: Option<(f32, f32)> = None;
            for k in 0..10 {
                let a = -1.2 + k as f32 * (2.5 * std::f32::consts::TAU / 12.0);
                let pt = (cx + rr * a.cos(), cy + rr * a.sin());
                if let Some((px, py)) = prev {
                    p.draw_line(px, py, pt.0, pt.1, lw, &color);
                }
                prev = Some(pt);
            }
            let (ex, ey) = prev.unwrap_or((cx, cy));
            p.draw_line(ex - s * 0.14, ey - s * 0.02, ex, ey, lw, &color);
            p.draw_line(ex, ey, ex - s * 0.02, ey + s * 0.14, lw, &color);
        }
        Icon::Delete => {
            let d = s * 0.24;
            p.draw_line(cx - d, cy - s * 0.18, cx + d, cy - s * 0.18, lw, &color);
            p.stroke_rounded_rect(
                Rect::new(cx - d * 0.68, cy - s * 0.18, d * 1.36, s * 0.50),
                1.2,
                lw,
                &color,
            );
        }
        Icon::Play => {
            let d = s * 0.22;
            p.draw_line(cx - d * 0.55, cy - d, cx + d * 0.65, cy, lw, &color);
            p.draw_line(cx + d * 0.65, cy, cx - d * 0.55, cy + d, lw, &color);
            p.draw_line(cx - d * 0.55, cy + d, cx - d * 0.55, cy - d, lw, &color);
        }
        Icon::Stop => {
            let d = s * 0.20;
            p.fill_rounded_rect(Rect::new(cx - d, cy - d, d * 2.0, d * 2.0), 1.5, &color);
        }
        Icon::Check => {
            let d = s * 0.24;
            p.draw_line(
                cx - d,
                cy + d * 0.05,
                cx - d * 0.25,
                cy + d * 0.7,
                lw,
                &color,
            );
            p.draw_line(
                cx - d * 0.25,
                cy + d * 0.7,
                cx + d,
                cy - d * 0.6,
                lw,
                &color,
            );
        }
        Icon::Info => {
            p.stroke_circle(cx, cy, s * 0.32, lw, &color);
            p.draw_line(cx, cy - s * 0.06, cx, cy + s * 0.16, lw, &color);
            p.fill_circle(cx, cy - s * 0.18, lw * 0.9, &color);
        }
    }
}

/// Standard WinUI button: 4px radius, `--control` fill, subtle bottom edge.
#[allow(clippy::too_many_arguments)]
pub fn button(
    ui: &mut VeltUi,
    r: Rect,
    label: &str,
    icon: Option<Icon>,
    tone: ButtonTone,
    small: bool,
    enabled: bool,
    action: UiAction,
) -> bool {
    let t = ui.theme;
    let hov = enabled && hovered(ui, r);
    let pressed = hov && ui.mouse_down;
    let neutral = is_neutral(ui);
    let (bg, fg) = button_colors(ui, tone, enabled, hov, pressed);
    if neutral {
        let radius = 8.0;
        if !small
            && enabled
            && tone != ButtonTone::Subtle
            && tone != ButtonTone::Danger
            && !t.high_contrast
        {
            ui.painter.draw_shadow_rounded_rect(r, radius, 0.16);
        }
        if bg.a > 0.01 {
            ui.painter.fill_rounded_rect(r, radius, &bg);
        }
        if tone == ButtonTone::Standard && (enabled || t.high_contrast) {
            ui.painter
                .stroke_rounded_rect(r, radius, 1.0, &t.control_line);
        }
        let text_style = if small { SMALL_MED } else { NSM_MED };
        let isz = if small { 13.0 } else { 16.0 };
        if let Some(ic) = icon {
            let has_text = !label.is_empty();
            if has_text {
                let tw = ui.painter.measure_text_width(label, text_style);
                let total = isz + 8.0 + tw;
                let start = r.x + (r.w - total) * 0.5;
                draw_icon(
                    ui,
                    ic,
                    Rect::new(start.round(), (r.y + (r.h - isz) * 0.5).round(), isz, isz),
                    fg,
                );
                ui.painter.draw_text(
                    label,
                    Rect::new(start + isz + 8.0, r.y, tw + 2.0, r.h),
                    text_style,
                    TextAlign::Left,
                    &fg,
                );
            } else {
                draw_icon(
                    ui,
                    ic,
                    Rect::new(
                        (r.x + (r.w - isz) * 0.5).round(),
                        (r.y + (r.h - isz) * 0.5).round(),
                        isz,
                        isz,
                    ),
                    fg,
                );
            }
        } else {
            ui.painter
                .draw_text(label, r, text_style, TextAlign::Center, &fg);
        }
        if enabled {
            ui.push_hit(r, action);
        }
        return hov;
    }
    if bg.a > 0.01 {
        ui.painter.fill_rounded_rect(r, RADIUS_MD, &bg);
    }
    match tone {
        _ if !enabled && !t.high_contrast => {}
        ButtonTone::Standard => {
            let line = t.control_line;
            ui.painter.stroke_rounded_rect(r, RADIUS_MD, 1.0, &line);
            if !pressed {
                ui.painter.draw_line(
                    r.x + 2.0,
                    r.y + r.h - 0.5,
                    r.x + r.w - 2.0,
                    r.y + r.h - 0.5,
                    1.0,
                    &t.control_edge,
                );
            }
        }
        ButtonTone::Accent | ButtonTone::Danger => {
            let top = D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.08,
            };
            ui.painter.stroke_rounded_rect(r, RADIUS_MD, 1.0, &top);
            if !pressed {
                ui.painter.draw_line(
                    r.x + 2.0,
                    r.y + r.h - 0.5,
                    r.x + r.w - 2.0,
                    r.y + r.h - 0.5,
                    1.0,
                    &alpha(
                        D2D1_COLOR_F {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 1.0,
                        },
                        0.3,
                    ),
                );
            }
        }
        ButtonTone::Subtle => {}
    }
    let text_style = if small { FontStyle::Body } else { BASE };
    let pad_x = if small { 9.0 } else { 11.0 };
    if let Some(ic) = icon {
        let isz = if small { 13.0 } else { 16.0 };
        let has_text = !label.is_empty();
        if has_text {
            let tw = ui.painter.measure_text_width(label, text_style);
            let total = isz + 8.0 + tw;
            let start = r.x + (r.w - total) * 0.5;
            draw_icon(
                ui,
                ic,
                Rect::new(start.round(), (r.y + (r.h - isz) * 0.5).round(), isz, isz),
                fg,
            );
            ui.painter.draw_text(
                label,
                Rect::new(start + isz + 8.0, r.y, tw + 2.0, r.h),
                text_style,
                TextAlign::Left,
                &fg,
            );
        } else {
            draw_icon(
                ui,
                ic,
                Rect::new(
                    (r.x + (r.w - isz) * 0.5).round(),
                    (r.y + (r.h - isz) * 0.5).round(),
                    isz,
                    isz,
                ),
                fg,
            );
        }
    } else {
        ui.painter.draw_text(
            label,
            Rect::new(r.x + pad_x, r.y, (r.w - pad_x * 2.0).max(0.0), r.h),
            text_style,
            TextAlign::Center,
            &fg,
        );
    }
    if enabled {
        ui.push_hit(r, action);
    }
    hov
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    Standard,
    Accent,
    Subtle,
    /// Destructive solid button (Neutral `data-tone="danger"`).
    Danger,
}

fn button_colors(
    ui: &VeltUi,
    tone: ButtonTone,
    enabled: bool,
    hovered: bool,
    pressed: bool,
) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
    let t = ui.theme;
    if !enabled {
        let fill = if t.high_contrast {
            t.surface
        } else {
            mix(t.surface, t.ink, 0.06)
        };
        return (fill, t.text_3);
    }
    match tone {
        ButtonTone::Danger => {
            let (fill, text) = t.destructive_button_colors();
            let fill = if hovered && !t.high_contrast {
                mix(fill, rgb_black(), 0.12)
            } else {
                fill
            };
            (fill, text)
        }
        ButtonTone::Accent => {
            let fill = if !hovered || t.high_contrast {
                t.accent
            } else if is_neutral(ui) {
                mix(t.accent, t.surface, 0.12)
            } else {
                alpha_mul(t.accent, 0.9)
            };
            (fill, t.accent_inv)
        }
        ButtonTone::Standard | ButtonTone::Subtle => {
            let fill = if tone == ButtonTone::Standard {
                if hovered { t.control_hover } else { t.control }
            } else if hovered {
                if is_neutral(ui) { t.track } else { t.subtle }
            } else {
                alpha(t.subtle, 0.0)
            };
            (fill, if pressed { t.text_2 } else { t.text_1 })
        }
    }
}

/// Measures a button width for a label + optional icon.
pub fn button_width(ui: &VeltUi, label: &str, icon: Option<Icon>, small: bool) -> f32 {
    let neutral = is_neutral(ui);
    let text_style = if small {
        if neutral { SMALL_MED } else { FontStyle::Body }
    } else if neutral {
        NSM_MED
    } else {
        BASE
    };
    let pad = if small {
        if neutral { 20.0 } else { 18.0 }
    } else if neutral {
        24.0
    } else {
        22.0
    };
    let tw = if label.is_empty() {
        0.0
    } else {
        ui.painter.measure_text_width(label, text_style)
    };
    let iw = if icon.is_some() {
        let isz = if small { 13.0 } else { 16.0 };
        if label.is_empty() { isz } else { isz + 8.0 }
    } else {
        0.0
    };
    (tw + iw + pad)
        .ceil()
        .max(if icon.is_some() && label.is_empty() {
            32.0
        } else {
            0.0
        })
}

pub fn icon_button(ui: &mut VeltUi, r: Rect, icon: Icon, action: UiAction) -> bool {
    let t = ui.theme;
    let hov = hovered(ui, r);
    let radius = if is_neutral(ui) { 8.0 } else { RADIUS_MD };
    if hov {
        let bg = if is_neutral(ui) { t.track } else { t.subtle };
        ui.painter.fill_rounded_rect(r, radius, &bg);
    }
    let isz = (r.w.min(r.h) * 0.5).clamp(12.0, 18.0);
    let ir = Rect::new(
        (r.x + (r.w - isz) * 0.5).round(),
        (r.y + (r.h - isz) * 0.5).round(),
        isz,
        isz,
    );
    draw_icon(ui, icon, ir, if hov { t.text_1 } else { t.text_2 });
    ui.push_hit(r, action);
    hov
}

/// WinUI SelectorBar (Tabs): 40px tall, active item gets a 16×3 accent
/// underline centered at the bottom; never a sliding pill background.
pub fn selector_tabs(
    ui: &mut VeltUi,
    x: f32,
    y: f32,
    labels: &[(&str, Option<u32>)],
    selected: usize,
    make_action: impl Fn(usize) -> UiAction,
) -> Rect {
    let t = ui.theme;
    if is_neutral(ui) {
        // Neutral `.ui-tabs`: grey trough + sliding white sheet thumb.
        let pad = 3.0_f32;
        let gap = 2.0_f32;
        let btn_h = 28.0_f32;
        let mut widths = [0.0_f32; 12];
        let mut total = 0.0_f32;
        for (i, (label, count)) in labels.iter().enumerate().take(12) {
            let tw = ui.painter.measure_text_width(label, NSM_MED);
            let cw = count.map_or(0.0, |_| {
                let mut b = [0u8; 12];
                let s = fmt_u32(&mut b, count.unwrap_or(0));
                4.0 + ui.painter.measure_text_width(s, SMALL)
            });
            widths[i] = (tw + cw + 20.0).ceil().max(36.0);
            total += widths[i];
            if i > 0 {
                total += gap;
            }
        }
        let track = Rect::new(x, y, (total + pad * 2.0).max(44.0), btn_h + pad * 2.0);
        ui.painter.fill_rounded_rect(track, 10.0, &t.track);
        let mut cx = x + pad;
        let mut thumb = Rect::default();
        for (i, &w) in widths.iter().enumerate().take(labels.len()) {
            if i == selected {
                thumb = Rect::new(cx, y + pad, w, btn_h);
                break;
            }
            cx += w + gap;
        }
        if thumb.w > 0.0 {
            let fill = match t.mode {
                crate::themes::ThemeMode::Light => t.raised,
                crate::themes::ThemeMode::Dark => crate::themes::rgb(0xffffff),
            };
            let fill = if t.mode == crate::themes::ThemeMode::Dark {
                D2D1_COLOR_F { a: 0.12, ..fill }
            } else {
                fill
            };
            if t.mode == crate::themes::ThemeMode::Light && !t.high_contrast {
                ui.painter.draw_shadow_rounded_rect(thumb, 7.0, 0.14);
            }
            ui.painter.fill_rounded_rect(thumb, 7.0, &fill);
        }
        let mut cx = x + pad;
        for (i, (label, count)) in labels.iter().enumerate().take(12) {
            let w = widths[i];
            let r = Rect::new(cx, y + pad, w, btn_h);
            let on = i == selected;
            let hov = hovered(ui, r);
            let fg = if on || hov { t.text_1 } else { t.text_2 };
            let tw = ui.painter.measure_text_width(label, NSM_MED);
            let cw = count.map_or(0.0, |_| {
                let mut b = [0u8; 12];
                let s = fmt_u32(&mut b, count.unwrap_or(0));
                4.0 + ui.painter.measure_text_width(s, SMALL)
            });
            let start = r.x + ((r.w - (tw + cw)) * 0.5).max(0.0);
            ui.painter.draw_text(
                label,
                Rect::new(start, r.y, tw + 2.0, r.h),
                NSM_MED,
                TextAlign::Left,
                &fg,
            );
            if let Some(n) = count {
                let mut b = [0u8; 12];
                let s = fmt_u32(&mut b, *n);
                ui.painter.draw_text(
                    s,
                    Rect::new(start + tw + 4.0, r.y, cw, r.h),
                    SMALL,
                    TextAlign::Left,
                    &if on { t.text_2 } else { t.text_3 },
                );
            }
            ui.push_hit(r, make_action(i));
            cx += w + gap;
        }
        return track;
    }
    let h = 40.0;
    let mut cx = x;
    for (i, (label, count)) in labels.iter().enumerate() {
        // Reserve the same width for both selection states.
        let tw = ui.painter.measure_text_width(label, BASE_SEMI);
        let cw = count.map_or(0.0, |_| {
            let mut b = [0u8; 12];
            let s = fmt_u32(&mut b, count.unwrap_or(0));
            ui.painter.measure_text_width(s, SMALL) + 4.0
        });
        let w = (tw + cw + 24.0).max(40.0).ceil();
        let r = Rect::new(cx, y, w, h);
        let on = i == selected;
        let hov = hovered(ui, r);
        if hov && !on {
            ui.painter.fill_rounded_rect(r, RADIUS_MD, &t.subtle);
        }
        let fg = if on || hov { t.text_1 } else { t.text_2 };
        let style = if on { BASE_SEMI } else { BASE };
        ui.painter.draw_text(
            label,
            Rect::new(r.x + 12.0, r.y, tw + 2.0, h),
            style,
            TextAlign::Left,
            &fg,
        );
        if let Some(n) = count {
            let mut b = [0u8; 12];
            let s = fmt_u32(&mut b, *n);
            ui.painter.draw_text(
                s,
                Rect::new(r.x + 12.0 + tw + 4.0, r.y, cw, h),
                SMALL,
                TextAlign::Left,
                &if on { t.text_2 } else { t.text_3 },
            );
        }
        if on {
            let ux = (r.x + r.w * 0.5 - 8.0).round();
            ui.painter
                .fill_rounded_rect(Rect::new(ux, r.y + h - 3.0, 16.0, 3.0), 2.0, &t.accent);
        }
        ui.push_hit(r, make_action(i));
        cx += w;
    }
    Rect::new(x, y, cx - x, h)
}

/// Fit the table without hiding its active sort. The optional final column
/// carries two counts and needs more space than a single resource reading.
pub(crate) fn fit_process_columns(
    cols: &mut [velt_state::SortColumn],
    len: &mut usize,
    active: velt_state::SortColumn,
    available: f32,
    col_width: f32,
    threads_width: f32,
) -> f32 {
    use velt_state::SortColumn::*;
    let mut width = *len as f32 * col_width;
    if cols[..*len].contains(&Threads) {
        width += threads_width - col_width;
    }
    for metric in [Net, Gpu, Disk, Threads, Cpu, Memory] {
        if width <= available || *len <= 1 {
            break;
        }
        if metric != active
            && let Some(i) = cols[..*len].iter().position(|&m| m == metric)
        {
            cols.copy_within(i + 1..*len, i);
            *len -= 1;
            width -= if metric == Threads {
                threads_width
            } else {
                col_width
            };
        }
    }
    width
}

#[inline]
pub fn fmt_u32(buf: &mut [u8; 12], mut n: u32) -> &str {
    let mut i = buf.len();
    if n == 0 {
        i -= 1;
        buf[i] = b'0';
    }
    while n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    std::str::from_utf8(&buf[i..]).unwrap_or("")
}

/// WinUI segmented control: square 4px corners, `--fill` trough with an inset
/// `--control-line` stroke and a control-coloured thumb.
pub fn segmented(
    ui: &mut VeltUi,
    x: f32,
    y: f32,
    options: &[&str],
    selected: usize,
    make_action: impl Fn(usize) -> UiAction,
) -> f32 {
    let t = ui.theme;
    if is_neutral(ui) {
        // Neutral `.ui-seg`: rounded grey trough (10px), 3px inset, 7px sheet thumb.
        let pad = 3.0_f32;
        let btn_h = 30.0_f32;
        let mut widths = [0.0_f32; 8];
        let mut total = 0.0_f32;
        for (i, label) in options.iter().enumerate().take(8) {
            let tw = ui.painter.measure_text_width(label, NSM_MED);
            widths[i] = (tw + 24.0).ceil().max(34.0);
            total += widths[i];
        }
        let trough = Rect::new(x, y, (total + pad * 2.0).max(44.0), btn_h + pad * 2.0);
        ui.painter.fill_rounded_rect(trough, 10.0, &t.track);
        let mut cx = x + pad;
        let mut thumb = Rect::default();
        for (i, &w) in widths.iter().enumerate().take(options.len()) {
            if i == selected {
                thumb = Rect::new(cx, y + pad, w, btn_h);
                break;
            }
            cx += w;
        }
        if thumb.w > 0.0 {
            let fill = match t.mode {
                crate::themes::ThemeMode::Light => t.raised,
                crate::themes::ThemeMode::Dark => D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.13,
                },
            };
            if t.mode == crate::themes::ThemeMode::Light && !t.high_contrast {
                ui.painter.draw_shadow_rounded_rect(thumb, 7.0, 0.14);
            }
            ui.painter.fill_rounded_rect(thumb, 7.0, &fill);
        }
        let mut cx = x + pad;
        for (i, label) in options.iter().enumerate().take(8) {
            let w = widths[i];
            let r = Rect::new(cx, y + pad, w, btn_h);
            let on = i == selected;
            let hov = hovered(ui, r);
            let fg = if on || hov { t.text_1 } else { t.text_2 };
            ui.painter
                .draw_text(label, r, NSM_MED, TextAlign::Center, &fg);
            ui.push_hit(r, make_action(i));
            cx += w;
        }
        return trough.w;
    }
    let h = 32.0;
    let mut widths = [0.0_f32; 8];
    let mut total = 0.0_f32;
    for (i, label) in options.iter().enumerate().take(8) {
        let tw = ui.painter.measure_text_width(label, BASE);
        widths[i] = (tw + 24.0).ceil().max(40.0);
        total += widths[i];
    }
    let trough = Rect::new(x, y, total.max(44.0), h);
    ui.painter.fill_rounded_rect(trough, RADIUS_MD, &t.subtle);
    ui.painter
        .stroke_rounded_rect(trough, RADIUS_MD, 1.0, &t.control_line);
    let mut cx = x;
    for (i, label) in options.iter().enumerate().take(8) {
        let w = widths[i];
        let r = Rect::new(cx, y, w, h);
        let on = i == selected;
        let hov = hovered(ui, r);
        if on {
            let thumb = Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0);
            let fill = if t.mode == crate::themes::ThemeMode::Light {
                crate::themes::rgb(0xffffff)
            } else {
                t.control
            };
            ui.painter.fill_rounded_rect(thumb, RADIUS_MD, &fill);
            ui.painter
                .stroke_rounded_rect(thumb, RADIUS_MD, 1.0, &t.control_line);
        }
        let fg = if on || hov { t.text_1 } else { t.text_2 };
        ui.painter.draw_text(label, r, BASE, TextAlign::Center, &fg);
        ui.push_hit(r, make_action(i));
        cx += w;
    }
    total.max(44.0)
}

pub fn segmented_width(ui: &VeltUi, options: &[&str]) -> f32 {
    let mut total = 0.0_f32;
    if is_neutral(ui) {
        for label in options {
            let tw = ui.painter.measure_text_width(label, NSM_MED);
            total += (tw + 24.0).ceil().max(34.0);
        }
        return (total + 6.0).max(44.0);
    }
    for label in options {
        let tw = ui.painter.measure_text_width(label, BASE);
        total += (tw + 24.0).ceil().max(40.0);
    }
    total.max(44.0)
}

/// WinUI toggle switch: 40×20 outlined pill, 12px thumb, accent fill when on.
pub fn switch(ui: &mut VeltUi, r: Rect, on: bool, action: UiAction) {
    let t = ui.theme;
    let pos = ui.switch_position(&action, on);
    if is_neutral(ui) {
        // Neutral base switch (`.ui-switch`): 40×22 pill, 16px thumb, ink fill.
        let track = Rect::new(r.x, r.y + (r.h - 22.0) * 0.5, 40.0, 22.0);
        let hov = hovered(ui, r);
        if on {
            ui.painter.fill_rounded_rect(track, 11.0, &t.accent);
        } else {
            let bg = alpha(t.ink, if hov { 0.28 } else { 0.20 });
            ui.painter.fill_rounded_rect(track, 11.0, &bg);
        }
        let tx = track.x + 11.0 + 18.0 * pos;
        let cy = track.y + 11.0;
        let thumb_col = if on {
            t.accent_inv
        } else {
            match t.mode {
                crate::themes::ThemeMode::Light => rgb_white(),
                crate::themes::ThemeMode::Dark => t.ink,
            }
        };
        ui.painter.fill_circle(tx, cy, 8.0, &thumb_col);
        ui.push_hit(r, action);
        return;
    }
    let track = Rect::new(r.x, r.y + (r.h - 20.0) * 0.5, 40.0, 20.0);
    let hov = hovered(ui, r);
    if on {
        ui.painter.fill_rounded_rect(track, 10.0, &t.accent);
    } else {
        ui.painter.stroke_rounded_rect(
            Rect::new(track.x + 0.5, track.y + 0.5, track.w - 1.0, track.h - 1.0),
            10.0,
            1.0,
            &t.text_3,
        );
        if hov {
            ui.painter
                .fill_rounded_rect(track, 10.0, &alpha(t.subtle, 0.5));
        }
    }
    let thumb_r = if hov { 6.9 } else { 6.0 };
    let tx = track.x + 10.0 + 20.0 * pos;
    let cy = track.y + 10.0;
    let thumb_col = if on { t.accent_inv } else { t.text_2 };
    ui.painter.fill_circle(tx, cy, thumb_r, &thumb_col);
    ui.push_hit(r, action);
}

pub fn checkbox(ui: &VeltUi, r: Rect, on: bool) {
    let t = ui.theme;
    if is_neutral(ui) {
        let size = 18.0_f32.min(r.w).min(r.h);
        let box_r = Rect::new(
            r.x + (r.w - size) * 0.5,
            r.y + (r.h - size) * 0.5,
            size,
            size,
        );
        let radius = 4.8;
        if on {
            ui.painter.fill_rounded_rect(box_r, radius, &t.accent);
            ui.draw_checkmark(
                box_r.x + box_r.w * 0.5,
                box_r.y + box_r.h * 0.5,
                &t.accent_inv,
            );
        } else {
            ui.painter
                .stroke_rounded_rect(box_r, radius, 1.5, &alpha(t.ink, 0.28));
        }
        return;
    }
    let size = r.w.min(r.h);
    let box_r = Rect::new(r.x, r.y + (r.h - size) * 0.5, size, size);
    if on {
        ui.painter.fill_rounded_rect(box_r, RADIUS_MD, &t.accent);
        ui.draw_checkmark(
            box_r.x + box_r.w * 0.5,
            box_r.y + box_r.h * 0.5,
            &t.accent_inv,
        );
    } else {
        ui.painter.fill_rounded_rect(box_r, RADIUS_MD, &t.subtle);
        ui.painter
            .stroke_rounded_rect(box_r, RADIUS_MD, 1.0, &t.text_3);
    }
}

/// Fluent text field (`fx-text`): 32px high, 4px corners, accent bottom line
/// when focused.
pub fn text_box(
    ui: &mut VeltUi,
    r: Rect,
    text: &str,
    placeholder: &str,
    focused_input: crate::FocusedInput,
    focus_action: UiAction,
    clear_action: Option<UiAction>,
) -> bool {
    let t = ui.theme;
    let focused = ui.is_input_focused(focused_input);
    let hov = hovered(ui, r);
    let text_style = if is_neutral(ui) { NSM } else { BASE };
    if is_neutral(ui) {
        let radius = 8.0;
        if !t.high_contrast {
            ui.painter.draw_shadow_rounded_rect(r, radius, 0.14);
        }
        ui.painter.fill_rounded_rect(r, radius, &t.control);
        let line = if focused { t.text_3 } else { t.control_line };
        ui.painter.stroke_rounded_rect(r, radius, 1.0, &line);
        if focused {
            // 3px ring: ink 10%
            ui.painter.stroke_rounded_rect(
                Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0),
                radius + 2.0,
                3.0,
                &alpha(t.ink, 0.10),
            );
        }
    } else {
        ui.painter.fill_rounded_rect(r, RADIUS_MD, &t.control);
        ui.painter
            .stroke_rounded_rect(r, RADIUS_MD, 1.0, &t.control_line);
        if focused {
            ui.painter.fill_rounded_rect(r, RADIUS_MD, &t.surface);
            ui.painter.draw_line(
                r.x + 1.0,
                r.y + r.h - 1.0,
                r.x + r.w - 1.0,
                r.y + r.h - 1.0,
                2.0,
                &t.accent,
            );
        } else {
            let edge = if hov {
                crate::themes::shared::kit::mix(t.control_edge, t.ink, 0.25)
            } else {
                t.control_edge
            };
            ui.painter.draw_line(
                r.x + 2.0,
                r.y + r.h - 1.0,
                r.x + r.w - 2.0,
                r.y + r.h - 1.0,
                1.0,
                &edge,
            );
        }
    }
    let icon_w = 28.0;
    let pad_l = 11.0;
    let text_r = Rect::new(r.x + pad_l, r.y, (r.w - pad_l - icon_w).max(0.0), r.h);
    let has_text = !text.is_empty();
    if focused_input == crate::FocusedInput::Search {
        ui.search_rect = r;
        ui.search_text_rect = text_r;
    }
    let slot = focused_input.slot().unwrap_or(crate::InputSlot::Search);
    let focus_w = (r.w
        - if has_text && clear_action.is_some() {
            28.0
        } else {
            0.0
        })
    .max(1.0);
    let focus_r = Rect::new(r.x, r.y, focus_w, r.h);
    ui.register_text_input_layout(slot, focus_r, text_r, text_style);
    ui.draw_input_text(slot, text, placeholder, text_r, text_style, focused, 1.0);
    ui.text_input_rects.push(r);
    ui.push_hit(focus_r, focus_action);
    if has_text && let Some(clear) = clear_action {
        let cr = Rect::new(r.x + r.w - 28.0, r.y + 4.0, 24.0, 24.0);
        icon_button(ui, cr, Icon::Close, clear);
    } else {
        draw_icon(
            ui,
            Icon::Search,
            Rect::new(r.x + r.w - 26.0, r.y + 8.0, 16.0, 16.0),
            t.text_3,
        );
    }
    hov
}

/// Draws the shared Fluent/Neutral header (title + optional note) and returns
/// the y coordinate below it.
pub fn page_header(
    ui: &mut VeltUi,
    area: Rect,
    title: &str,
    note: Option<&str>,
    actions_h: f32,
) -> f32 {
    let t = ui.theme;
    let neutral = is_neutral(ui);
    let scale = ui.painter.font_scale().max(1.0);
    let title_y = if neutral { 14.0 } else { 12.0 };
    let title_h = (36.0 * scale).ceil();
    let note_y = title_y + title_h + 4.0;
    let note_h = (18.0 * scale).ceil();
    let base = if note.is_some() {
        note_y + note_h + 8.0
    } else {
        64.0
    };
    ui.painter.draw_text(
        title,
        Rect::new(
            area.x + 24.0,
            area.y + title_y,
            (area.w - 48.0).max(80.0),
            title_h,
        ),
        if neutral { NTITLE } else { TITLE },
        TextAlign::Left,
        &t.text_1,
    );
    if let Some(n) = note {
        ui.painter.draw_text(
            n,
            Rect::new(
                area.x + 24.0,
                area.y + note_y,
                (area.w - 48.0).max(80.0),
                note_h,
            ),
            if neutral { NSM } else { BASE },
            TextAlign::Left,
            &t.text_2,
        );
    }
    area.y + base.max(actions_h + 24.0)
}

/// Standard scroll viewport helper: clamps scroll state, clips drawing and
/// returns the pixel offset applied to content.
pub fn begin_scroll(ui: &mut VeltUi, viewport: Rect, content_h: f32) -> f32 {
    ui.list_scroll.viewport = viewport;
    ui.list_scroll.content_h = content_h.max(viewport.h);
    ui.list_scroll.clamp(viewport.h, content_h.max(viewport.h));
    ui.list_scroll.offset.round()
}

#[inline]
fn rgb_white() -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    }
}

#[inline]
fn rgb_black() -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    }
}

/// Fluent InfoBar: tinted accent/warn surface with a round glyph.
pub fn info_bar(ui: &VeltUi, r: Rect, text: &str, tone: InfoTone) {
    let t = ui.theme;
    let color = match tone {
        InfoTone::Info => t.accent,
        InfoTone::Warn => t.amber,
    };
    let bg = mix(t.surface, color, 0.09);
    ui.painter.fill_rounded_rect(r, RADIUS_MD, &bg);
    ui.painter.stroke_rounded_rect(r, RADIUS_MD, 1.0, &t.border);
    let cy = r.y + r.h * 0.5;
    let cx = r.x + 20.0;
    ui.painter.fill_circle(cx, cy, 7.5, &color);
    if matches!(tone, InfoTone::Warn) {
        ui.painter.draw_text(
            "!",
            Rect::new(cx - 6.0, cy - 8.0, 12.0, 16.0),
            SMALL_MED,
            TextAlign::Center,
            &t.accent_inv,
        );
    } else {
        ui.painter.draw_text(
            "i",
            Rect::new(cx - 6.0, cy - 8.0, 12.0, 16.0),
            SMALL_MED,
            TextAlign::Center,
            &t.accent_inv,
        );
    }
    ui.painter.draw_text(
        text,
        Rect::new(r.x + 36.0, r.y, (r.w - 48.0).max(20.0), r.h),
        BASE,
        TextAlign::Left,
        &t.text_1,
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoTone {
    Info,
    Warn,
}

/// Ellipsis-safe label: if text overflows the rect, draws a truncated string
/// using a stack buffer (zero allocation).
pub fn draw_ellipsis(
    ui: &VeltUi,
    text: &str,
    r: Rect,
    style: FontStyle,
    align: TextAlign,
    color: &D2D1_COLOR_F,
) {
    if r.w <= 4.0 {
        return;
    }
    if ui.painter.measure_text_width(text, style) <= r.w {
        ui.painter.draw_text(text, r, style, align, color);
        return;
    }
    let ell = "…";
    let ell_w = ui.painter.measure_text_width(ell, style);
    if ell_w > r.w {
        return;
    }
    let mut buf = [0u8; 192];
    let mut len = 0usize;
    let mut w = 0.0_f32;
    for ch in text.chars() {
        let mut tmp = [0u8; 4];
        let s = ch.encode_utf8(&mut tmp);
        let sb = s.as_bytes();
        if len + sb.len() > buf.len() - ell.len() {
            break;
        }
        let cw = ui.painter.measure_text_width(s, style);
        if w + cw + ell_w > r.w {
            break;
        }
        buf[len..len + sb.len()].copy_from_slice(sb);
        len += sb.len();
        w += cw;
    }
    buf[len..len + ell.len()].copy_from_slice(ell.as_bytes());
    let out = std::str::from_utf8(&buf[..len + ell.len()]).unwrap_or(ell);
    ui.painter.draw_text(out, r, style, align, color);
}

/// Circular avatar with the first uppercase character of a user name.
pub fn avatar(ui: &VeltUi, r: Rect, user: &str, active: bool) {
    let t = ui.theme;
    if active {
        ui.painter
            .fill_circle(r.x + r.w * 0.5, r.y + r.h * 0.5, r.w * 0.5, &t.ink);
    } else {
        ui.painter
            .fill_circle(r.x + r.w * 0.5, r.y + r.h * 0.5, r.w * 0.5, &t.subtle);
    }
    let first = user
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .next()
        .unwrap_or('?');
    let mut b = [0u8; 4];
    let s = first.encode_utf8(&mut b);
    ui.painter.draw_text(
        s,
        r,
        SMALL_MED,
        TextAlign::Center,
        &if active { t.ink_inv } else { t.text_2 },
    );
}

/// Ring gauge (Fluent strokes: 3–8 width, round caps) used by memory page and widgets.
pub fn ring_gauge(
    ui: &VeltUi,
    r: Rect,
    ratio: f32,
    width: f32,
    track: D2D1_COLOR_F,
    color: D2D1_COLOR_F,
) {
    let cx = r.x + r.w * 0.5;
    let cy = r.y + r.h * 0.5;
    let rad = (r.w.min(r.h) * 0.5 - width * 0.5).max(1.0);
    ui.painter.draw_ring_progress(
        cx,
        cy,
        rad,
        width,
        ratio.clamp(0.0, 1.0) * 100.0,
        track,
        color,
    );
}

/// Reserve a full slot for Settings. Drop group captions/separators before
/// shrinking the targets, including in the short Plus rail with one extra tab.
pub(crate) fn nav_metrics(
    available: f32,
    rows: usize,
    group_space: f32,
    height: f32,
    gap: f32,
) -> (bool, f32) {
    let gaps = rows as f32 * gap;
    let slots = (rows + 1) as f32;
    let grouped = available >= slots * height + gaps + group_space;
    let free = available - gaps - if grouped { group_space } else { 0.0 };
    (grouped, (free / slots).floor().clamp(1.0, height))
}

/// Vertical WinUI accent bar used as the selected-item indicator (3×16px).
#[cfg(feature = "theme-fluent")]
pub fn nav_indicator(ui: &VeltUi, x: f32, y: f32) {
    ui.painter
        .fill_rounded_rect(Rect::new(x, y, 3.0, 16.0), 1.5, &ui.theme.accent);
}

/// Leave the recovery controls reachable even when opening a settings sub-page.
pub(crate) fn settings_warning(
    ui: &mut VeltUi,
    content_x: f32,
    mut content_y: f32,
    content_w: f32,
) -> f32 {
    let t = ui.theme;
    if let Some(msg) = ui.settings_warning {
        let ss = &velt_core::i18n::strings().ui_settings;
        let warn_r = Rect::new(content_x, content_y + 8.0, content_w, 38.0);
        ui.painter
            .fill_rounded_rect(warn_r, 6.0, &alpha(t.danger, 0.08));
        ui.painter
            .stroke_rounded_rect(warn_r, 6.0, 1.0, &alpha(t.danger, 0.32));
        let btn_w = 72.0;
        let btn_y = warn_r.y + 4.0;
        let export_x = warn_r.x + warn_r.w - 8.0 - btn_w;
        let retry_x = export_x - 8.0 - btn_w;
        ui.painter.draw_text(
            msg,
            Rect::new(
                warn_r.x + 12.0,
                warn_r.y,
                (retry_x - warn_r.x - 20.0).max(60.0),
                warn_r.h,
            ),
            SMALL,
            TextAlign::Left,
            &t.danger,
        );
        button(
            ui,
            Rect::new(retry_x, btn_y, btn_w, 30.0),
            ss.btn_retry,
            None,
            ButtonTone::Standard,
            false,
            true,
            UiAction::RetrySettingsSave,
        );
        button(
            ui,
            Rect::new(export_x, btn_y, btn_w, 30.0),
            ss.btn_export,
            None,
            ButtonTone::Standard,
            false,
            true,
            UiAction::ExportSettingsJson,
        );
        content_y = warn_r.y + warn_r.h + 4.0;
    }

    content_y
}
