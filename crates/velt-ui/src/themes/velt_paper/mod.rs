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
            (rgb(0x145ec1), rgb(0xffffff), rgba(0x145ec1, 0.12))
        }
        (ThemeMode::Dark, AccentColor::Cobalt) => {
            (rgb(0x76b6f7), rgb(0x111113), rgba(0x76b6f7, 0.18))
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
            (rgb(0x76a9dc), rgb(0x111113), rgba(0x76a9dc, 0.16))
        }
        (ThemeMode::Light, AccentColor::Violet) => {
            (rgb(0x7c3aed), rgb(0xffffff), rgba(0x7c3aed, 0.12))
        }
        (ThemeMode::Dark, AccentColor::Violet) => {
            (rgb(0x8b5cf6), rgb(0xffffff), rgba(0x8b5cf6, 0.18))
        }
        (ThemeMode::Light, AccentColor::Custom) => {
            (rgb(0x145ec1), rgb(0xffffff), rgba(0x145ec1, 0.12))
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
            sky_top: rgb(0xdae6ee),
            sky: rgb(0xebf2f6),
            raised: rgb(0xffffff),
            surface: rgb(0xfdfdfe),
            sidebar: rgb(0xebf2f6),
            panel: rgb(0xf6f8fa),
            subtle: rgb(0xedf1f5),
            track: rgb(0xe4eaf0),
            hover: rgb(0xf1f5f8),
            selected: rgb(0xe8eff6),
            nav_active: rgb(0xffffff),
            border: rgba(0x121b20, 0.10),
            border_strong: rgba(0x121b20, 0.14),
            text_1: rgb(0x121b20),
            text_2: rgb(0x3f4950),
            text_3: rgb(0x626a70),
            ink: rgb(0x121b20),
            ink_inv: rgb(0xffffff),
            accent,
            focus: accent,
            accent_inv,
            accent_soft,
            success: rgb(0x16a34a),
            amber: rgb(0xd97706),
            danger: rgb(0xdc2626),
            card: rgb(0xf6f8fa),
            card_line: rgba(0x121b20, 0.10),
            layer: rgb(0xfdfdfe),
            control: rgb(0xffffff),
            control_hover: rgb(0xf1f5f8),
            control_line: rgba(0x121b20, 0.10),
            control_edge: rgba(0x121b20, 0.14),
            mica_a: transparent(),
            mica_b: transparent(),
            ok: rgb(0x16a34a),
        },
        ThemeMode::Dark => ThemeTokens {
            sky_top: rgb(0x070b0e),
            sky: rgb(0x0c1216),
            raised: rgb(0x21272c),
            surface: rgb(0x171c20),
            sidebar: rgb(0x0c1216),
            panel: rgb(0x1d2328),
            subtle: rgb(0x242a30),
            track: rgb(0x2a313c),
            hover: rgb(0x21272c),
            selected: rgb(0x282f36),
            nav_active: rgb(0x21272c),
            border: rgba(0xffffff, 0.085),
            border_strong: rgba(0xedf1f2, 0.15),
            text_1: rgb(0xedf1f2),
            text_2: rgb(0xb8bfc3),
            text_3: rgb(0x8a9297),
            ink: rgb(0xedf1f2),
            ink_inv: rgb(0x111113),
            accent,
            focus: accent,
            accent_inv,
            accent_soft,
            success: rgb(0x4ade80),
            amber: rgb(0xfbbf24),
            danger: rgb(0xf87171),
            card: rgb(0x1d2328),
            card_line: rgba(0xffffff, 0.085),
            layer: rgb(0x171c20),
            control: rgb(0x21272c),
            control_hover: rgb(0x21272c),
            control_line: rgba(0xffffff, 0.085),
            control_edge: rgba(0xedf1f2, 0.15),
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
    // A translucent selection may need a slightly stronger caption, but it
    // should not turn every secondary label into a headline.
    for bg in [theme.selected, theme.subtle, selected] {
        if contrast(theme.text_3, bg) < 4.5 {
            theme.text_3 = match theme.mode {
                ThemeMode::Light => rgb(0x545c62),
                ThemeMode::Dark => rgb(0xaab3ba),
            };
            if contrast(theme.text_3, bg) < 4.5 {
                theme.text_3 = theme.text_2;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_peaks_are_legible_on_selected_rows() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for accent in [AccentColor::Multi, AccentColor::Cobalt] {
                let theme = build(ThemeId::VeltPaper, mode, accent, None);
                for bg in [theme.surface, theme.selected, theme.hover] {
                    assert!(contrast(theme.accent, bg) >= 4.5);
                }
            }
        }
    }
}
