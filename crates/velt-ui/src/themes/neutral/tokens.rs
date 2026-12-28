//! Neutral theme tokens copied verbatim from `src/neutral/neutral.css`
//! (shadcn/ui neutral palette). Neutral deliberately ignores the user's peak
//! accent colour: emphasis uses the deepest ink, red only for danger.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::themes::{AccentColor, Theme, ThemeId, ThemeMode, ThemeTokens, rgb};

const fn rect_rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

/// Geometry / motion constants from the prototype.
pub const RADIUS_CARD: f32 = 12.0;
pub const RADIUS_CONTROL: f32 = 8.0;
pub const RADIUS_NAV: f32 = 8.0;

pub const TITLEBAR_H: f32 = 48.0;
pub const NAV_WIDE: f32 = 232.0; // 14.5rem
pub const NAV_COMPACT: f32 = 52.0; // 3.25rem
pub const NAV_OVERLAY_W: f32 = 256.0; // w-64
pub const NAV_MINIMAL_W: f32 = 720.0;
pub const NAV_AUTO_WIDE_W: f32 = 1100.0;

/// `--peak`: neutral ignores user accent and uses ink / paper tokens.
pub(crate) const fn peak(mode: ThemeMode) -> D2D1_COLOR_F {
    match mode {
        ThemeMode::Light => rgb(0x171717),
        ThemeMode::Dark => rgb(0xf5f5f5),
    }
}

/// `--on-ink` (text painted on `--peak` / `--ink`).
pub(crate) const fn on_ink(mode: ThemeMode) -> D2D1_COLOR_F {
    match mode {
        ThemeMode::Light => rgb(0xfafafa),
        ThemeMode::Dark => rgb(0x171717),
    }
}

pub(crate) fn build(
    id: ThemeId,
    mode: ThemeMode,
    accent_color: AccentColor,
    custom_hex: Option<u32>,
) -> Theme {
    let accent = peak(mode);
    let accent_inv = on_ink(mode);
    let tokens = match mode {
        ThemeMode::Light => ThemeTokens {
            // --sky-top / --sky (#fafafa)
            sky_top: rgb(0xfafafa),
            sky: rgb(0xfafafa),
            // --raised / --sheet / --card
            raised: rgb(0xffffff),
            surface: rgb(0xffffff),
            sidebar: rgb(0xfafafa),
            panel: rgb(0xffffff),
            // --fill: rgb(0 0 0 / 0.03), --fill-2: rgb(0 0 0 / 0.055)
            subtle: rect_rgba(0, 0, 0, 0.03),
            track: rect_rgba(0, 0, 0, 0.055),
            hover: rect_rgba(0, 0, 0, 0.03),
            selected: rect_rgba(0, 0, 0, 0.055),
            nav_active: rect_rgba(0, 0, 0, 0.055),
            // --line: #e5e5e5
            border: rgb(0xe5e5e5),
            border_strong: rgb(0xa3a3a3),
            text_1: rgb(0x0a0a0a),
            text_2: rgb(0x525252),
            text_3: rgb(0x6b6b6b),
            ink: rgb(0x0a0a0a),
            ink_inv: rgb(0xfafafa),
            accent,
            focus: rgb(0x0a0a0a),
            accent_inv,
            accent_soft: rect_rgba(0, 0, 0, 0.055),
            success: rgb(0x525252),
            amber: rgb(0xa16207),
            danger: rgb(0xdc2626),
            card: rgb(0xffffff),
            card_line: rgb(0xe5e5e5),
            layer: rgb(0xffffff),
            control: rgb(0xffffff),
            control_hover: rgb(0xf5f5f5),
            control_line: rgb(0xe5e5e5),
            control_edge: rgb(0xe5e5e5),
            mica_a: rect_rgba(0, 0, 0, 0.0),
            mica_b: rect_rgba(0, 0, 0, 0.0),
            ok: rgb(0x525252),
        },
        ThemeMode::Dark => ThemeTokens {
            // --sky-top / --sky (#171717)
            sky_top: rgb(0x171717),
            sky: rgb(0x171717),
            raised: rgb(0x171717),
            // --sheet (#0a0a0a)
            surface: rgb(0x0a0a0a),
            sidebar: rgb(0x171717),
            panel: rgb(0x121212),
            // --fill: white 5%, --fill-2: white 9%
            subtle: rect_rgba(255, 255, 255, 0.05),
            track: rect_rgba(255, 255, 255, 0.09),
            hover: rect_rgba(255, 255, 255, 0.05),
            selected: rect_rgba(255, 255, 255, 0.09),
            nav_active: rect_rgba(255, 255, 255, 0.09),
            // --line: white 10%
            border: rect_rgba(255, 255, 255, 0.10),
            border_strong: rect_rgba(255, 255, 255, 0.22),
            text_1: rgb(0xfafafa),
            text_2: rgb(0xb8b8b8),
            text_3: rgb(0xa1a1a1),
            ink: rgb(0xfafafa),
            ink_inv: rgb(0x171717),
            accent,
            focus: rgb(0xfafafa),
            accent_inv,
            accent_soft: rect_rgba(255, 255, 255, 0.09),
            success: rgb(0xb8b8b8),
            amber: rgb(0xe0b341),
            danger: rgb(0xf87171),
            // --card: #121212
            card: rgb(0x121212),
            card_line: rect_rgba(255, 255, 255, 0.10),
            layer: rgb(0x0a0a0a),
            // --control: white 4%, hover 9%, line/edge 14%
            control: rect_rgba(255, 255, 255, 0.04),
            control_hover: rect_rgba(255, 255, 255, 0.09),
            control_line: rect_rgba(255, 255, 255, 0.14),
            control_edge: rect_rgba(255, 255, 255, 0.14),
            mica_a: rect_rgba(0, 0, 0, 0.0),
            mica_b: rect_rgba(0, 0, 0, 0.0),
            ok: rgb(0xb8b8b8),
        },
    };
    // Neutral ignores the selected peak swatch in its visuals, but keeps the
    // user's preference stored on the Theme for the picker/persistence.
    let _ = custom_hex;
    tokens.into_theme(id, mode, accent_color, custom_hex)
}

pub(crate) fn adjust_contrast(_theme: &mut Theme) {}
