//! WinUI 3 / Fluent 2 tokens copied verbatim from the React prototype
//! (`src/fluent/fluent.css`).
//!
//! Neutral composes the shared motion helper `cubic_bezier` from this file;
//! the Fluent token builders themselves are only consumed when Fluent is built.

#![cfg_attr(not(feature = "theme-fluent"), allow(dead_code))]

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use super::super::{AccentColor, Theme, ThemeId, ThemeMode, ThemeTokens, rgb};

const fn rect_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

pub(crate) const fn accent_peak(mode: ThemeMode, accent: AccentColor) -> D2D1_COLOR_F {
    match (mode, accent) {
        (ThemeMode::Light, AccentColor::Orange) => rgb(0xb83b0a),
        (ThemeMode::Light, AccentColor::Emerald) => rgb(0x0f7050),
        (ThemeMode::Light, AccentColor::Violet) => rgb(0x6b4fc0),
        (ThemeMode::Light, AccentColor::Mono) => rgb(0x3b3b3b),
        (ThemeMode::Light, _) => rgb(0x005fb8),
        (ThemeMode::Dark, AccentColor::Orange) => rgb(0xffa37a),
        (ThemeMode::Dark, AccentColor::Emerald) => rgb(0x6fd6a8),
        (ThemeMode::Dark, AccentColor::Violet) => rgb(0xbda8ff),
        (ThemeMode::Dark, AccentColor::Mono) => rgb(0xd6d6d6),
        (ThemeMode::Dark, _) => rgb(0x60cdff),
    }
}

pub(crate) fn build(
    id: ThemeId,
    mode: ThemeMode,
    accent_color: AccentColor,
    custom_hex: Option<u32>,
) -> Theme {
    let custom_accent_hex = custom_hex.map(|hex| hex & 0x00FF_FFFF);
    let accent = match (accent_color, custom_accent_hex) {
        (AccentColor::Custom, Some(hex)) => rgb(hex),
        _ => accent_peak(mode, accent_color),
    };
    let accent_soft = D2D1_COLOR_F {
        r: accent.r,
        g: accent.g,
        b: accent.b,
        a: 0.14,
    };
    let tokens = match mode {
        ThemeMode::Light => ThemeTokens {
            sky_top: rgb(0xf3f3f3),
            sky: rgb(0xf3f3f3),
            raised: rgb(0xfcfcfc),
            surface: rgb(0xfbfbfb),
            sidebar: rgb(0xf3f3f3),
            panel: rgb(0xfbfbfb),
            subtle: rect_rgba(0, 0, 0, 0.037),
            track: rect_rgba(0, 0, 0, 0.06),
            hover: rect_rgba(0, 0, 0, 0.037),
            selected: rect_rgba(0, 0, 0, 0.06),
            nav_active: rect_rgba(0, 0, 0, 0.06),
            border: rect_rgba(0, 0, 0, 0.075),
            border_strong: rect_rgba(0, 0, 0, 0.17),
            text_1: rgb(0x1b1b1b),
            text_2: rgb(0x5a5a5a),
            text_3: rgb(0x696969),
            ink: rgb(0x1b1b1b),
            ink_inv: rgb(0xffffff),
            accent,
            focus: rgb(0x1b1b1b),
            accent_inv: rgb(0xffffff),
            accent_soft,
            success: rgb(0x0f7b0f),
            amber: rgb(0x9d5d00),
            danger: rgb(0xc42b1c),
            card: rect_rgba(255, 255, 255, 0.72),
            card_line: rect_rgba(0, 0, 0, 0.065),
            layer: rect_rgba(255, 255, 255, 0.5),
            control: rect_rgba(255, 255, 255, 0.78),
            control_hover: rect_rgba(249, 249, 249, 0.6),
            control_line: rect_rgba(0, 0, 0, 0.075),
            control_edge: rect_rgba(0, 0, 0, 0.17),
            mica_a: rect_rgba(120, 168, 220, 0.16),
            mica_b: rect_rgba(186, 160, 214, 0.12),
            ok: rgb(0x0f7b0f),
        },
        ThemeMode::Dark => ThemeTokens {
            sky_top: rgb(0x202020),
            sky: rgb(0x202020),
            raised: rgb(0x2c2c2c),
            surface: rgb(0x2b2b2b),
            sidebar: rgb(0x202020),
            panel: rgb(0x2b2b2b),
            subtle: rect_rgba(255, 255, 255, 0.05),
            track: rect_rgba(255, 255, 255, 0.085),
            hover: rect_rgba(255, 255, 255, 0.05),
            selected: rect_rgba(255, 255, 255, 0.085),
            nav_active: rect_rgba(255, 255, 255, 0.085),
            border: rect_rgba(255, 255, 255, 0.08),
            border_strong: rect_rgba(255, 255, 255, 0.05),
            text_1: rgb(0xffffff),
            text_2: rgb(0xcccccc),
            text_3: rgb(0xa0a0a0),
            ink: rgb(0xffffff),
            ink_inv: rgb(0x000000),
            accent,
            focus: rgb(0xffffff),
            accent_inv: rgb(0x000000),
            accent_soft,
            success: rgb(0x6ccb5f),
            amber: rgb(0xfce100),
            danger: rgb(0xff99a4),
            card: rect_rgba(255, 255, 255, 0.05),
            card_line: rect_rgba(0, 0, 0, 0.16),
            layer: rect_rgba(58, 58, 58, 0.3),
            control: rect_rgba(255, 255, 255, 0.061),
            control_hover: rect_rgba(255, 255, 255, 0.084),
            control_line: rect_rgba(255, 255, 255, 0.075),
            control_edge: rect_rgba(255, 255, 255, 0.05),
            mica_a: rect_rgba(70, 110, 160, 0.2),
            mica_b: rect_rgba(110, 80, 140, 0.14),
            ok: rgb(0x6ccb5f),
        },
    };
    tokens.into_theme(id, mode, accent_color, custom_accent_hex)
}

/// Fluent keeps the prototype's exact token values; no contrast clamping.
pub(crate) fn adjust_contrast(_theme: &mut Theme) {}

// ---------------------------------------------------------------------------
// Style constants shared by the Fluent renderer.
// ---------------------------------------------------------------------------

pub const RADIUS_MD: f32 = 4.0;
pub const RADIUS_XL: f32 = 8.0;

pub const TITLEBAR_H: f32 = 48.0;
pub const NAV_WIDE: f32 = 248.0;
pub const NAV_COMPACT: f32 = 48.0;
pub const NAV_OVERLAY_W: f32 = 256.0;
pub const NAV_MINIMAL_W: f32 = 720.0;
pub const NAV_AUTO_WIDE_W: f32 = 1100.0;

/// `cubic-bezier(x1, y1, x2, y2)` evaluator (Newton-free, fixed 8 steps is
/// plenty for the short UI curves used by the prototype).
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let bez = |t: f32, a: f32, b: f32| {
        3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t
    };
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut t = x;
    for _ in 0..12 {
        let cx = bez(t, x1, x2);
        if cx < x {
            lo = t;
        } else {
            hi = t;
        }
        t = (lo + hi) * 0.5;
    }
    bez(t, y1, y2)
}

/// Fluent motion curves from the prototype (`DECEL = [0.1, 0.9, 0.2, 1]`).
pub fn decel(x: f32) -> f32 {
    cubic_bezier(0.1, 0.9, 0.2, 1.0, x)
}
