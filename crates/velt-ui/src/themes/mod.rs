//! Multi-theme abstraction: static-dispatch theme ids, token resolution and
//! per-theme style constants. Everything on this path is `Copy` / `&'static`.
//!
//! - `velt_paper` — the original Velt theme (top navigation, sky horizon).
//! - `fluent` — WinUI 3 / Fluent 2 (left navigation, Mica backdrop).
//! - `neutral` — shadcn/ui neutral greyscale (left navigation, flat sheet).
//!
//! Single-theme builds compile only the selected theme module; `theme-all`
//! compiles every theme plus the settings theme switcher.

#[cfg(not(any(
    feature = "theme-paper",
    feature = "theme-fluent",
    feature = "theme-neutral"
)))]
compile_error!(
    "velt-ui requires at least one theme feature: enable `theme-paper`, `theme-fluent`, `theme-neutral` or `theme-all`."
);

// Compiled in paper builds; also kept for the no-feature fallback so the only
// diagnostic in a misconfigured build is the clear `compile_error!` above.
#[cfg(any(
    feature = "theme-paper",
    not(any(
        feature = "theme-paper",
        feature = "theme-fluent",
        feature = "theme-neutral"
    ))
))]
pub mod velt_paper;

// Shared widgets, kit helpers, graph and management pages are composed by both
// Fluent and Neutral, so they are compiled for either feature and never import
// a concrete theme module.
#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
pub(crate) mod shared;

#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
pub mod fluent;

#[cfg(feature = "theme-neutral")]
pub mod neutral;

#[cfg(feature = "theme-switcher")]
pub(crate) mod curtain;

#[cfg(feature = "theme-switcher")]
pub(crate) mod style_picker;

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccentColor {
    Mono = 0,
    Cobalt = 1,
    Emerald = 2,
    Orange = 3,
    Multi = 4,
    Violet = 5,
    Custom = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricKind {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
    Npu,
    History,
}

/// Surface material used behind the application shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeBackdrop {
    /// Vertical sky gradient with the animated horizon curve (Velt paper).
    SkyHorizon,
    /// WinUI 3 Mica: base sky with two soft radial tints (Fluent).
    Mica,
    /// Flat greyscale sky behind a bordered sheet card (Neutral).
    Flat,
}

/// Control / geometry family. All differences between themes that are not
/// colors are addressed through these `const fn` accessors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeStyle {
    Paper,
    Fluent,
    Neutral,
}

impl ThemeStyle {
    pub const fn backdrop(self) -> ThemeBackdrop {
        match self {
            Self::Paper => ThemeBackdrop::SkyHorizon,
            Self::Fluent => ThemeBackdrop::Mica,
            Self::Neutral => ThemeBackdrop::Flat,
        }
    }

    pub const fn card_radius(self) -> f32 {
        match self {
            Self::Paper => 10.0,
            Self::Fluent => 8.0,
            Self::Neutral => 12.0,
        }
    }

    pub const fn control_radius(self) -> f32 {
        match self {
            Self::Paper => 8.0,
            Self::Fluent => 4.0,
            Self::Neutral => 8.0,
        }
    }

    pub const fn uses_left_nav(self) -> bool {
        match self {
            Self::Paper => false,
            Self::Fluent => true,
            Self::Neutral => true,
        }
    }

    /// Fluent charts paint load in the accent colour instead of ink.
    pub const fn accent_charts(self) -> bool {
        match self {
            Self::Paper => false,
            Self::Fluent => true,
            // Neutral: greyscale only, charts use ink.
            Self::Neutral => false,
        }
    }

    /// Neutral ignores the user's peak colour and uses ink/paper contrast.
    pub const fn ignores_accent(self) -> bool {
        matches!(self, Self::Neutral)
    }
}

/// Identifier of a compiled-in theme. Variants are gated by Cargo features so
/// single-theme binaries physically exclude every other theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeId {
    #[cfg(feature = "theme-paper")]
    VeltPaper,
    #[cfg(feature = "theme-fluent")]
    Fluent,
    #[cfg(feature = "theme-neutral")]
    Neutral,
    #[cfg(not(any(
        feature = "theme-paper",
        feature = "theme-fluent",
        feature = "theme-neutral"
    )))]
    Missing,
}

impl ThemeId {
    pub const ALL: &'static [ThemeId] = &[
        #[cfg(feature = "theme-paper")]
        ThemeId::VeltPaper,
        #[cfg(feature = "theme-fluent")]
        ThemeId::Fluent,
        #[cfg(feature = "theme-neutral")]
        ThemeId::Neutral,
    ];

    pub const fn compiled_default() -> Self {
        #[cfg(feature = "theme-paper")]
        {
            Self::VeltPaper
        }
        #[cfg(all(not(feature = "theme-paper"), feature = "theme-fluent"))]
        {
            Self::Fluent
        }
        #[cfg(all(
            not(feature = "theme-paper"),
            not(feature = "theme-fluent"),
            feature = "theme-neutral"
        ))]
        {
            Self::Neutral
        }
        #[cfg(not(any(
            feature = "theme-paper",
            feature = "theme-fluent",
            feature = "theme-neutral"
        )))]
        {
            Self::Missing
        }
    }

    /// Canonical persisted identifier.
    pub const fn id(self) -> &'static str {
        match self {
            #[cfg(feature = "theme-paper")]
            Self::VeltPaper => "velt-paper",
            #[cfg(feature = "theme-fluent")]
            Self::Fluent => "fluent",
            #[cfg(feature = "theme-neutral")]
            Self::Neutral => "neutral",
            #[cfg(not(any(
                feature = "theme-paper",
                feature = "theme-fluent",
                feature = "theme-neutral"
            )))]
            Self::Missing => "",
        }
    }

    /// Parses a persisted identifier. Unknown or uncompiled themes return
    /// `None`; callers silently fall back to [`ThemeId::compiled_default`].
    pub fn from_id(value: &str) -> Option<Self> {
        #[cfg(feature = "theme-paper")]
        if value.eq_ignore_ascii_case("velt-paper")
            || value.eq_ignore_ascii_case("paper")
            || value.eq_ignore_ascii_case("velt")
        {
            return Some(Self::VeltPaper);
        }
        #[cfg(feature = "theme-fluent")]
        if value.eq_ignore_ascii_case("fluent")
            || value.eq_ignore_ascii_case("winui")
            || value.eq_ignore_ascii_case("winui3")
        {
            return Some(Self::Fluent);
        }
        #[cfg(feature = "theme-neutral")]
        if value.eq_ignore_ascii_case("neutral")
            || value.eq_ignore_ascii_case("neutral-gray")
            || value.eq_ignore_ascii_case("shadcn")
        {
            return Some(Self::Neutral);
        }
        let _ = value;
        None
    }

    /// Resolves a persisted identifier with silent fallback to the compiled
    /// default theme (single-theme builds never fail on foreign ids).
    pub fn resolve_or_default(value: &str) -> Self {
        Self::from_id(value).unwrap_or(Self::compiled_default())
    }

    pub const fn style(self) -> ThemeStyle {
        match self {
            #[cfg(feature = "theme-paper")]
            Self::VeltPaper => ThemeStyle::Paper,
            #[cfg(feature = "theme-fluent")]
            Self::Fluent => ThemeStyle::Fluent,
            #[cfg(feature = "theme-neutral")]
            Self::Neutral => ThemeStyle::Neutral,
            #[cfg(not(any(
                feature = "theme-paper",
                feature = "theme-fluent",
                feature = "theme-neutral"
            )))]
            Self::Missing => ThemeStyle::Paper,
        }
    }

    pub const fn backdrop(self) -> ThemeBackdrop {
        self.style().backdrop()
    }
}

/// Complete resolved token set of one theme in one mode. `Copy` and
/// allocation-free; [`ThemeTokens::into_theme`] attaches identity metadata.
#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub sky_top: D2D1_COLOR_F,
    pub sky: D2D1_COLOR_F,
    pub raised: D2D1_COLOR_F,
    pub surface: D2D1_COLOR_F,
    pub sidebar: D2D1_COLOR_F,
    pub panel: D2D1_COLOR_F,
    pub subtle: D2D1_COLOR_F,
    pub track: D2D1_COLOR_F,
    pub hover: D2D1_COLOR_F,
    pub selected: D2D1_COLOR_F,
    pub nav_active: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub border_strong: D2D1_COLOR_F,
    pub text_1: D2D1_COLOR_F,
    pub text_2: D2D1_COLOR_F,
    pub text_3: D2D1_COLOR_F,
    pub ink: D2D1_COLOR_F,
    pub ink_inv: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub focus: D2D1_COLOR_F,
    pub accent_inv: D2D1_COLOR_F,
    pub accent_soft: D2D1_COLOR_F,
    pub success: D2D1_COLOR_F,
    pub amber: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    // Fluent / WinUI 3 material and control tokens (unused by paper).
    pub card: D2D1_COLOR_F,
    pub card_line: D2D1_COLOR_F,
    pub layer: D2D1_COLOR_F,
    pub control: D2D1_COLOR_F,
    pub control_hover: D2D1_COLOR_F,
    pub control_line: D2D1_COLOR_F,
    pub control_edge: D2D1_COLOR_F,
    pub mica_a: D2D1_COLOR_F,
    pub mica_b: D2D1_COLOR_F,
    pub ok: D2D1_COLOR_F,
}

impl ThemeTokens {
    pub const fn into_theme(
        self,
        id: ThemeId,
        mode: ThemeMode,
        accent_color: AccentColor,
        custom_accent_hex: Option<u32>,
    ) -> Theme {
        Theme {
            id,
            mode,
            accent_color,
            custom_accent_hex,
            sky_top: self.sky_top,
            sky: self.sky,
            raised: self.raised,
            surface: self.surface,
            sidebar: self.sidebar,
            panel: self.panel,
            subtle: self.subtle,
            track: self.track,
            hover: self.hover,
            selected: self.selected,
            nav_active: self.nav_active,
            border: self.border,
            border_strong: self.border_strong,
            text_1: self.text_1,
            text_2: self.text_2,
            text_3: self.text_3,
            ink: self.ink,
            ink_inv: self.ink_inv,
            accent: self.accent,
            focus: self.focus,
            high_contrast: false,
            accent_inv: self.accent_inv,
            accent_soft: self.accent_soft,
            success: self.success,
            amber: self.amber,
            danger: self.danger,
            card: self.card,
            card_line: self.card_line,
            layer: self.layer,
            control: self.control,
            control_hover: self.control_hover,
            control_line: self.control_line,
            control_edge: self.control_edge,
            mica_a: self.mica_a,
            mica_b: self.mica_b,
            ok: self.ok,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub id: ThemeId,
    pub mode: ThemeMode,
    pub accent_color: AccentColor,
    pub custom_accent_hex: Option<u32>,
    /// Upper sky gradient stop (also paints the seamless top navigation bar).
    pub sky_top: D2D1_COLOR_F,
    /// Lower sky gradient stop meeting the horizon curve.
    pub sky: D2D1_COLOR_F,
    /// Elevated surface for active glider pills, drawers, and popovers.
    pub raised: D2D1_COLOR_F,
    pub surface: D2D1_COLOR_F,
    pub sidebar: D2D1_COLOR_F,
    pub panel: D2D1_COLOR_F,
    pub subtle: D2D1_COLOR_F,
    pub track: D2D1_COLOR_F,
    pub hover: D2D1_COLOR_F,
    pub selected: D2D1_COLOR_F,
    pub nav_active: D2D1_COLOR_F,
    pub border: D2D1_COLOR_F,
    pub border_strong: D2D1_COLOR_F,
    pub text_1: D2D1_COLOR_F,
    pub text_2: D2D1_COLOR_F,
    pub text_3: D2D1_COLOR_F,
    pub ink: D2D1_COLOR_F,
    pub ink_inv: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    /// A visible outline/text token even when the user's swatch matches the panel.
    pub focus: D2D1_COLOR_F,
    pub high_contrast: bool,
    pub accent_inv: D2D1_COLOR_F,
    pub accent_soft: D2D1_COLOR_F,
    pub success: D2D1_COLOR_F,
    pub amber: D2D1_COLOR_F,
    pub danger: D2D1_COLOR_F,
    /// WinUI / Fluent card fill (`--card`).
    pub card: D2D1_COLOR_F,
    pub card_line: D2D1_COLOR_F,
    /// Nav-pane content layer fill (`--layer`).
    pub layer: D2D1_COLOR_F,
    pub control: D2D1_COLOR_F,
    pub control_hover: D2D1_COLOR_F,
    pub control_line: D2D1_COLOR_F,
    pub control_edge: D2D1_COLOR_F,
    pub mica_a: D2D1_COLOR_F,
    pub mica_b: D2D1_COLOR_F,
    pub ok: D2D1_COLOR_F,
}

pub const fn rgb(hex: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a: 1.0,
    }
}

pub const fn rgba(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

pub const fn transparent() -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    }
}

pub(crate) fn luminance(color: D2D1_COLOR_F) -> f32 {
    let channel = |s: f32| {
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

pub(crate) fn contrast(a: D2D1_COLOR_F, b: D2D1_COLOR_F) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub(crate) fn foreground(bg: D2D1_COLOR_F) -> D2D1_COLOR_F {
    if luminance(bg) > 0.179_129 {
        rgb(0)
    } else {
        rgb(0xffffff)
    }
}

impl AccentColor {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Cobalt,
            2 => Self::Emerald,
            3 => Self::Orange,
            4 => Self::Multi,
            5 => Self::Violet,
            6 => Self::Custom,
            _ => Self::Mono,
        }
    }

    pub fn label(self) -> &'static str {
        let s = &velt_core::i18n::strings().ui_theme;
        match self {
            Self::Mono => s.accent_mono,
            Self::Cobalt => s.accent_cobalt,
            Self::Emerald => s.accent_emerald,
            Self::Orange => s.accent_orange,
            Self::Multi => s.accent_multi,
            Self::Violet => s.accent_violet,
            Self::Custom => s.accent_custom,
        }
    }
}

#[derive(Clone, Copy)]
struct SystemColors {
    background: D2D1_COLOR_F,
    text: D2D1_COLOR_F,
    disabled: D2D1_COLOR_F,
    highlight: D2D1_COLOR_F,
    highlight_text: D2D1_COLOR_F,
}

#[cfg(windows)]
fn system_colors() -> Option<SystemColors> {
    use windows::Win32::{
        Graphics::Gdi::{
            COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
            GetSysColor,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        },
    };
    let mut state = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: read-only SPI query, state lives for the call; the scheme pointer is not retained.
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            state.cbSize,
            Some((&raw mut state).cast()),
            Default::default(),
        )
        .ok()?;
    }
    if state.dwFlags.0 & HCF_HIGHCONTRASTON.0 == 0 {
        return None;
    }
    let color = |index| {
        // SAFETY: these are system-defined COLOR_* indices. COLORREF stores BGR.
        let bgr = unsafe { GetSysColor(index) };
        rgb(bgr.swap_bytes() >> 8)
    };
    Some(SystemColors {
        background: color(COLOR_WINDOW),
        text: color(COLOR_WINDOWTEXT),
        disabled: color(COLOR_GRAYTEXT),
        highlight: color(COLOR_HIGHLIGHT),
        highlight_text: color(COLOR_HIGHLIGHTTEXT),
    })
}

#[cfg(not(windows))]
fn system_colors() -> Option<SystemColors> {
    None
}

// No system calls on the hot drawing path. Tests inject deterministic palettes.
thread_local! {
    static SYSTEM: std::cell::Cell<Option<SystemColors>> =
        std::cell::Cell::new(if cfg!(test) { None } else { system_colors() });
}

impl Theme {
    /// Solid warning action. The tint used for warning text on dark surfaces
    /// is too light to use behind a white button label.
    pub(crate) fn destructive_button_colors(self) -> (D2D1_COLOR_F, D2D1_COLOR_F) {
        if self.high_contrast {
            return (self.accent, self.accent_inv);
        }
        let fill = if self.mode == ThemeMode::Dark {
            rgb(0xb91c1c)
        } else {
            self.danger
        };
        (fill, rgb(0xffffff))
    }

    pub fn refresh_system_colors() {
        SYSTEM.set(system_colors());
    }

    fn apply_system_colors(mut self, p: SystemColors) -> Self {
        self.high_contrast = true;
        self.sky_top = p.background;
        self.sky = p.background;
        self.raised = p.background;
        self.surface = p.background;
        self.sidebar = p.background;
        self.panel = p.background;
        self.subtle = p.background;
        self.track = p.background;
        self.hover = p.background;
        self.selected = p.background;
        self.nav_active = p.background;
        self.border = p.text;
        self.border_strong = p.text;
        self.text_1 = p.text;
        self.text_2 = p.text;
        self.text_3 = if contrast(p.disabled, p.background) >= 4.5 {
            p.disabled
        } else {
            p.text
        };
        self.ink = p.text;
        self.ink_inv = p.background;
        self.accent = p.highlight;
        self.accent_inv = p.highlight_text;
        self.accent_soft = rgba(0, 0.);
        self.focus = if contrast(p.highlight, p.background) >= 4.5 {
            p.highlight
        } else {
            p.text
        };
        self.success = p.text;
        self.amber = p.text;
        self.danger = p.text;
        self.card = p.background;
        self.card_line = p.text;
        self.layer = p.background;
        self.control = p.background;
        self.control_hover = p.background;
        self.control_line = p.text;
        self.control_edge = p.text;
        self.mica_a = p.background;
        self.mica_b = p.background;
        self.ok = p.text;
        self
    }

    /// Resolves a concrete theme by id, mode and accent. Zero allocation.
    pub fn for_theme(
        id: ThemeId,
        mode: ThemeMode,
        accent_color: AccentColor,
        custom_hex: Option<u32>,
    ) -> Self {
        let mut theme = match id {
            #[cfg(feature = "theme-paper")]
            ThemeId::VeltPaper => velt_paper::build(id, mode, accent_color, custom_hex),
            #[cfg(feature = "theme-fluent")]
            ThemeId::Fluent => shared::tokens::build(id, mode, accent_color, custom_hex),
            #[cfg(feature = "theme-neutral")]
            ThemeId::Neutral => neutral::tokens::build(id, mode, accent_color, custom_hex),
            #[cfg(not(any(
                feature = "theme-paper",
                feature = "theme-fluent",
                feature = "theme-neutral"
            )))]
            ThemeId::Missing => velt_paper::build(id, mode, accent_color, custom_hex),
        };
        if let Some(p) = SYSTEM.get() {
            return theme.apply_system_colors(p);
        }
        match id {
            #[cfg(feature = "theme-paper")]
            ThemeId::VeltPaper => velt_paper::adjust_contrast(&mut theme),
            #[cfg(feature = "theme-fluent")]
            ThemeId::Fluent => shared::tokens::adjust_contrast(&mut theme),
            #[cfg(feature = "theme-neutral")]
            ThemeId::Neutral => neutral::tokens::adjust_contrast(&mut theme),
            #[cfg(not(any(
                feature = "theme-paper",
                feature = "theme-fluent",
                feature = "theme-neutral"
            )))]
            ThemeId::Missing => {}
        }
        theme
    }

    /// Light theme of the compiled default theme.
    pub fn light() -> Self {
        Self::with_accent(ThemeMode::Light, AccentColor::Multi)
    }

    /// Dark theme of the compiled default theme.
    pub fn dark() -> Self {
        Self::with_accent(ThemeMode::Dark, AccentColor::Multi)
    }

    pub fn with_accent(mode: ThemeMode, accent_color: AccentColor) -> Self {
        Self::with_custom_accent(mode, accent_color, None)
    }

    /// Resolves with the compiled default theme id (compatibility entry).
    pub fn with_custom_accent(
        mode: ThemeMode,
        accent_color: AccentColor,
        custom_hex: Option<u32>,
    ) -> Self {
        Self::for_theme(ThemeId::compiled_default(), mode, accent_color, custom_hex)
    }

    /// Resolves for an explicit theme id.
    pub fn with_theme_custom_accent(
        id: ThemeId,
        mode: ThemeMode,
        accent_color: AccentColor,
        custom_hex: Option<u32>,
    ) -> Self {
        Self::for_theme(id, mode, accent_color, custom_hex)
    }

    pub const fn style(&self) -> ThemeStyle {
        self.id.style()
    }

    pub const fn backdrop(&self) -> ThemeBackdrop {
        self.id.backdrop()
    }

    pub fn set_accent(&mut self, accent: AccentColor) {
        *self = Self::for_theme(self.id, self.mode, accent, self.custom_accent_hex);
    }

    pub const fn metric_color(&self, _kind: MetricKind) -> D2D1_COLOR_F {
        if self.high_contrast {
            return self.focus;
        }
        if self.style().accent_charts() {
            return self.accent;
        }
        self.ink
    }

    pub fn toggle(&mut self) {
        let next = match self.mode {
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::Light,
        };
        *self = Self::for_theme(self.id, next, self.accent_color, self.custom_accent_hex);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_id_round_trips_and_unknown_ids_fall_back() {
        for &id in ThemeId::ALL {
            assert_eq!(ThemeId::from_id(id.id()), Some(id));
            assert_eq!(ThemeId::resolve_or_default(id.id()), id);
        }
        assert_eq!(
            ThemeId::resolve_or_default("not-a-theme"),
            ThemeId::compiled_default()
        );
        assert!(!ThemeId::compiled_default().id().is_empty());
    }

    #[test]
    fn custom_contrast_preserves_swatch_but_keeps_foreground_and_focus_visible() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            for hex in [
                0x00ff00, 0xffffff, 0, 0x777777, 0xf7f7f8, 0x16171a, 0x25272d,
            ] {
                for &id in ThemeId::ALL {
                    let t = Theme::for_theme(id, mode, AccentColor::Custom, Some(hex));
                    assert_eq!(t.custom_accent_hex, Some(hex));
                    assert!(contrast(t.accent, t.accent_inv) >= 4.5);
                    for bg in [t.surface, t.panel, t.subtle, t.hover, t.selected] {
                        let over = |fg: f32, base: f32| fg * bg.a + base * (1.0 - bg.a);
                        let bg = D2D1_COLOR_F {
                            r: over(bg.r, t.surface.r),
                            g: over(bg.g, t.surface.g),
                            b: over(bg.b, t.surface.b),
                            a: 1.0,
                        };
                        assert!(contrast(t.focus, bg) >= 3., "{id:?} {mode:?} focus");
                        assert!(
                            contrast(t.text_3, bg) >= 4.5,
                            "{id:?} {mode:?} muted text: {}",
                            contrast(t.text_3, bg)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn high_contrast_overrides_manual_accents_without_losing_user_settings() {
        for (bg, fg) in [(0, 0xffffff), (0xffffff, 0)] {
            let p = SystemColors {
                background: rgb(bg),
                text: rgb(fg),
                disabled: rgb(0x787878),
                highlight: rgb(fg),
                highlight_text: rgb(bg),
            };
            let t = Theme::with_custom_accent(ThemeMode::Dark, AccentColor::Custom, Some(0xff00ff))
                .apply_system_colors(p);
            assert!(t.high_contrast);
            assert_eq!(t.custom_accent_hex, Some(0xff00ff));
            assert!(contrast(t.surface, t.focus) >= 4.5);
            assert!(contrast(t.accent, t.accent_inv) >= 4.5);
            assert_eq!(t.accent_soft.a, 0.);
        }
    }

    #[test]
    fn theme_toggle_preserves_accent_and_updates_mode() {
        let mut t = Theme::with_accent(ThemeMode::Light, AccentColor::Cobalt);
        assert_eq!(t.mode, ThemeMode::Light);
        assert_eq!(t.accent_color, AccentColor::Cobalt);
        let light_accent = t.accent;
        t.toggle();
        assert_eq!(t.mode, ThemeMode::Dark);
        assert_eq!(t.accent_color, AccentColor::Cobalt);
        assert_ne!(t.accent.r, light_accent.r);
    }

    #[test]
    fn theme_toggle_and_set_accent_preserve_custom_accent_hex() {
        let mut t =
            Theme::with_custom_accent(ThemeMode::Light, AccentColor::Custom, Some(0xE11D48));
        assert_eq!(t.custom_accent_hex, Some(0xE11D48));
        let expected_r = |t: &Theme| {
            if t.style() == ThemeStyle::Neutral {
                Theme::for_theme(t.id, t.mode, AccentColor::Mono, None)
                    .accent
                    .r
            } else {
                (0xE1 as f32) / 255.0
            }
        };
        assert!((t.accent.r - expected_r(&t)).abs() < 0.001);

        t.toggle();
        assert_eq!(t.mode, ThemeMode::Dark);
        assert_eq!(t.accent_color, AccentColor::Custom);
        assert_eq!(t.custom_accent_hex, Some(0xE11D48));
        assert!((t.accent.r - expected_r(&t)).abs() < 0.001);

        t.set_accent(AccentColor::Cobalt);
        assert_eq!(t.custom_accent_hex, Some(0xE11D48));
        t.set_accent(AccentColor::Custom);
        assert_eq!(t.custom_accent_hex, Some(0xE11D48));
        assert!((t.accent.r - expected_r(&t)).abs() < 0.001);
    }

    #[test]
    fn accent_color_from_u8_maps_all_variants() {
        assert_eq!(AccentColor::from_u8(0), AccentColor::Mono);
        assert_eq!(AccentColor::from_u8(1), AccentColor::Cobalt);
        assert_eq!(AccentColor::from_u8(2), AccentColor::Emerald);
        assert_eq!(AccentColor::from_u8(3), AccentColor::Orange);
        assert_eq!(AccentColor::from_u8(4), AccentColor::Multi);
        assert_eq!(AccentColor::from_u8(5), AccentColor::Violet);
        assert_eq!(AccentColor::from_u8(6), AccentColor::Custom);
        assert_eq!(AccentColor::from_u8(99), AccentColor::Mono);
    }
}
