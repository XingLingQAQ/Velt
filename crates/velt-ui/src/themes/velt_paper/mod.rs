//! Velt paper theme — the original monochrome ink + cobalt `--peak` look:
//! top navigation, seamless sky gradient and horizon curve.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use super::{
    AccentColor, Theme, ThemeId, ThemeMode, ThemeTokens, contrast, foreground, rgb, rgba,
    transparent,
};

pub const fn accent_palette(
    mode: ThemeMode,
    accent: AccentColor,
) -> (D2D1_COLOR_F, D2D1_COLOR_F, D2D1_COLOR_F) {
    match (mode, accent) {
        (ThemeMode::Light, AccentColor::Mono) => {
            (rgb(0x18181b), rgb(0xffffff), rgba(0x18181b, 0.08))
        }
        (ThemeMode::Dark, AccentColor::Mono) => {
            (rgb(0xf4f4f5), rgb(0x111113), rgba(0xf4f4f5, 0.12))
        }
        (ThemeMode::Light, AccentColor::Cobalt) => {
            (rgb(0x2563eb), rgb(0xffffff), rgba(0x2563eb, 0.12))
        }
        (ThemeMode::Dark, AccentColor::Cobalt) => {
            (rgb(0x60a5fa), rgb(0x111113), rgba(0x60a5fa, 0.18))
        }
        (ThemeMode::Light, AccentColor::Emerald) => {
            (rgb(0x059669), rgb(0xffffff), rgba(0x059669, 0.12))
        }
        (ThemeMode::Dark, AccentColor::Emerald) => {
            (rgb(0x10b981), rgb(0xffffff), rgba(0x10b981, 0.18))
        }
        (ThemeMode::Light, AccentColor::Orange) => {
            (rgb(0xea580c), rgb(0xffffff), rgba(0xea580c, 0.12))
        }
        (ThemeMode::Dark, AccentColor::Orange) => {
            (rgb(0xf97316), rgb(0xffffff), rgba(0xf97316, 0.18))
        }
        (ThemeMode::Light, AccentColor::Multi) => {
            (rgb(0x3a6898), rgb(0xffffff), rgba(0x3a6898, 0.10))
        }
        (ThemeMode::Dark, AccentColor::Multi) => {
            (rgb(0x6897c8), rgb(0x111113), rgba(0x6897c8, 0.16))
        }
        (ThemeMode::Light, AccentColor::Violet) => {
            (rgb(0x7c3aed), rgb(0xffffff), rgba(0x7c3aed, 0.12))
        }
        (ThemeMode::Dark, AccentColor::Violet) => {
            (rgb(0x8b5cf6), rgb(0xffffff), rgba(0x8b5cf6, 0.18))
        }
        (ThemeMode::Light, AccentColor::Custom) => {
            (rgb(0x2563eb), rgb(0xffffff), rgba(0x2563eb, 0.12))
        }
        (ThemeMode::Dark, AccentColor::Custom) => {
            (rgb(0x3b82f6), rgb(0xffffff), rgba(0x3b82f6, 0.18))
        }
    }
}

pub(super) fn build(
    id: ThemeId,
    mode: ThemeMode,
    accent_color: AccentColor,
    custom_hex: Option<u32>,
) -> Theme {
    let custom_accent_hex = custom_hex.map(|hex| hex & 0x00FF_FFFF);
    let (accent, _, accent_soft) = match (accent_color, custom_accent_hex) {
        (AccentColor::Custom, Some(hex)) => {
            let c = rgb(hex);
            let inv = foreground(c);
            let soft_a = match mode {
                ThemeMode::Light => 0.12,
                ThemeMode::Dark => 0.18,
            };
            (c, inv, rgba(hex, soft_a))
        }
        _ => accent_palette(mode, accent_color),
    };
    let accent_inv = foreground(accent);
    let tokens = match mode {
        ThemeMode::Light => ThemeTokens {
            sky_top: rgb(0xdbe4eb),
            sky: rgb(0xe9eff3),
            raised: rgb(0xffffff),
            surface: rgb(0xfdfdfe),
            sidebar: rgb(0xe9eff3),
            panel: rgb(0xf6f8fa),
            subtle: rgb(0xedf1f5),
            track: rgb(0xe4eaf0),
            hover: rgb(0xf1f5f8),
            selected: rgb(0xe8eff6),
            nav_active: rgb(0xffffff),
            border: rgba(0x1a2026, 0.08),
            border_strong: rgba(0x1a2026, 0.14),
            text_1: rgb(0x1a2026),
            text_2: rgb(0x535b63),
            text_3: rgb(0x5b646d),
            ink: rgb(0x1a2026),
            ink_inv: rgb(0xffffff),
            accent,
            focus: accent,
            accent_inv,
            accent_soft,
            success: rgb(0x16a34a),
            amber: rgb(0xd97706),
            danger: rgb(0xdc2626),
            card: rgb(0xf6f8fa),
            card_line: rgba(0x1a2026, 0.08),
            layer: rgb(0xfdfdfe),
            control: rgb(0xffffff),
            control_hover: rgb(0xf1f5f8),
            control_line: rgba(0x1a2026, 0.08),
            control_edge: rgba(0x1a2026, 0.14),
            mica_a: transparent(),
            mica_b: transparent(),
            ok: rgb(0x16a34a),
        },
        ThemeMode::Dark => ThemeTokens {
            sky_top: rgb(0x0d1115),
            sky: rgb(0x14191f),
            raised: rgb(0x262c34),
            surface: rgb(0x1d2229),
            sidebar: rgb(0x14191f),
            panel: rgb(0x212730),
            subtle: rgb(0x272e38),
            track: rgb(0x2a313c),
            hover: rgb(0x252b34),
            selected: rgb(0x2b333e),
            nav_active: rgb(0x262c34),
            border: rgba(0xf0f3f6, 0.08),
            border_strong: rgba(0xf0f3f6, 0.15),
            text_1: rgb(0xf0f3f6),
            text_2: rgb(0xb2bac2),
            text_3: rgb(0x9aa4ae),
            ink: rgb(0xf0f3f6),
            ink_inv: rgb(0x111113),
            accent,
            focus: accent,
            accent_inv,
            accent_soft,
            success: rgb(0x4ade80),
            amber: rgb(0xfbbf24),
            danger: rgb(0xf87171),
            card: rgb(0x212730),
            card_line: rgba(0xf0f3f6, 0.08),
            layer: rgb(0x1d2229),
            control: rgb(0x262c34),
            control_hover: rgb(0x252b34),
            control_line: rgba(0xf0f3f6, 0.08),
            control_edge: rgba(0xf0f3f6, 0.15),
            mica_a: transparent(),
            mica_b: transparent(),
            ok: rgb(0x4ade80),
        },
    };
    tokens.into_theme(id, mode, accent_color, custom_accent_hex)
}

/// Contrast corrections that keep focus and tertiary text visible.
pub(super) fn adjust_contrast(theme: &mut Theme) {
    // Use the composited selection, not just a bare panel, for contrast.
    let a = theme.accent_soft.a;
    let sel = theme.selected;
    let selected = D2D1_COLOR_F {
        r: sel.r * (1. - a) + theme.accent_soft.r * a,
        g: sel.g * (1. - a) + theme.accent_soft.g * a,
        b: sel.b * (1. - a) + theme.accent_soft.b * a,
        a: 1.,
    };
    if [
        theme.surface,
        theme.panel,
        theme.hover,
        theme.subtle,
        selected,
    ]
    .iter()
    .any(|bg| contrast(theme.accent, *bg) < 4.5)
    {
        theme.focus = theme.ink;
    }
    if contrast(theme.text_3, selected) < 4.5 {
        theme.text_3 = theme.text_1;
    }
}
