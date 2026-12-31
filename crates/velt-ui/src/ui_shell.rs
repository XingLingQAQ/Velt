//! Window shell, theme, language and resource lifecycle state for `VeltUi`.

use super::*;

impl VeltUi {
    pub fn resize(&mut self, phys_w: u32, phys_h: u32, dpi: u32) {
        let scale = (dpi.max(96) as f32) / 96.0;
        let width = (phys_w as f32 / scale).max(1.0);
        if self.width.round() != width.round() {
            self.reset_strip_geometry();
            // An automatic breakpoint is a resize, not a user-initiated fold.
            // Switch the rail width and its label visibility in the same frame.
            #[cfg(feature = "theme-fluent")]
            if self.fluent.nav_target_w(self.width) != self.fluent.nav_target_w(width) {
                self.fluent.nav_init = false;
                self.fluent.nav_ind_y = None;
            }
            #[cfg(feature = "theme-neutral")]
            if self.neutral.nav_target_w(self.width) != self.neutral.nav_target_w(width) {
                self.neutral.nav_init = false;
            }
        }
        self.width = width;
        let height = (phys_h as f32 / scale).max(1.0);
        if self.height.round() != height.round() {
            self.nav_indicator_y = None;
            #[cfg(feature = "theme-fluent")]
            if self.active_tab == ActiveTab::Settings {
                self.fluent.nav_ind_y = None;
            }
        }
        self.height = height;
        self.painter.resize(phys_w, phys_h);
    }

    pub fn release_gpu_resources(&mut self) {
        self.painter.release_gpu_resources();
        self.proc_cache_key = None;
        self.process_motion = Default::default();
        self.perf_text_key = None;
        self.history_cache_key = None;
        self.history_point_key = None;
        self.heatmap_cache_key = None;
    }

    /// Cold-path cleanup when hiding the window to the tray: releases GPU resources and
    /// rebuildable UI caches so background resident memory stays minimal.
    pub fn trim_for_tray_hide(&mut self) {
        self.painter.trim_caches();
        self.icon_cache.clear();
        self.clear_history();
        self.fmt_buf.clear();
        self.fmt_buf.shrink_to(256);
        self.label_buf.clear();
        self.label_buf.shrink_to(256);
        self.context_titles.clear();
        self.context_titles.shrink_to(2048);
        self.hit_regions.clear();
        self.hit_regions.shrink_to_fit();
        self.dbl_regions.clear();
        self.dbl_regions.shrink_to_fit();
        self.rclick_regions.clear();
        self.rclick_regions.shrink_to_fit();
        self.text_input_rects.clear();
        self.text_input_rects.shrink_to_fit();
        self.clear_text_input_layouts();
        self.cached_proc_items.clear();
        self.cached_proc_items.shrink_to_fit();
        self.proc_cache_key = None;
        self.process_motion = Default::default();
        self.perf_text_key = None;
    }

    pub fn discard_resources(&mut self) {
        self.painter.discard_resources();
        self.fmt_buf.clear();
        self.fmt_buf.shrink_to(256);
        self.context_titles.clear();
        self.context_titles.shrink_to(2048);
        self.hit_regions.clear();
        self.dbl_regions.clear();
        self.rclick_regions.clear();
        self.text_input_rects.clear();
        self.clear_text_input_layouts();
        self.cached_proc_items.clear();
        self.cached_proc_items.shrink_to_fit();
        self.proc_cache_key = None;
        self.process_motion = Default::default();
    }

    pub fn set_render_preference(&mut self, pref: RenderPreference) {
        self.painter.set_render_preference(pref);
    }

    pub fn row_height(&self) -> f32 {
        match self.row_density {
            0 => 28.0,
            2 => 40.0,
            _ => 34.0,
        }
    }

    pub fn apply_theme(
        &mut self,
        dark: bool,
        follow_system: bool,
        accent: AccentColor,
        custom_hex: Option<u32>,
    ) {
        self.theme_follow_system = follow_system;
        self.accent_color = accent;
        self.custom_accent_hex = custom_hex;
        let mode = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        self.theme = Theme::for_theme(self.theme.id, mode, accent, custom_hex);
    }

    pub const fn theme_id(&self) -> ThemeId {
        self.theme.id
    }

    pub const fn is_fluent(&self) -> bool {
        matches!(self.theme.style(), ThemeStyle::Fluent)
    }

    pub const fn is_neutral(&self) -> bool {
        matches!(self.theme.style(), ThemeStyle::Neutral)
    }

    /// Left-navigation themes paint a sky frame around their content surface.
    pub const fn uses_left_nav(&self) -> bool {
        self.theme.style().uses_left_nav()
    }

    /// Switches the resolved theme id immediately, keeping the current
    /// mode / accent settings. Runtime UI switching through the Velt+ theme
    /// switcher uses the animated curtain instead.
    pub fn set_sidebar_state(&mut self, state: u8) {
        let nav = match state {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        };
        #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
        {
            self.fluent.nav_wide = nav;
            self.fluent.nav_init = false;
        }
        #[cfg(feature = "theme-neutral")]
        {
            self.neutral.nav_wide = nav;
            self.neutral.nav_init = false;
        }
        #[cfg(not(any(feature = "theme-fluent", feature = "theme-neutral")))]
        let _ = nav;
    }

    pub fn sidebar_state(&self) -> u8 {
        #[cfg(feature = "theme-neutral")]
        if self.is_neutral() {
            return match self.neutral.nav_wide {
                Some(true) => 1,
                Some(false) => 2,
                None => 0,
            };
        }
        #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
        if self.is_fluent() {
            return match self.fluent.nav_wide {
                Some(true) => 1,
                Some(false) => 2,
                None => 0,
            };
        }
        0
    }

    pub fn set_theme_id(&mut self, id: ThemeId) {
        if self.theme.id == id {
            return;
        }
        let (mode, accent, custom) = (self.theme.mode, self.accent_color, self.custom_accent_hex);
        self.theme = Theme::for_theme(id, mode, accent, custom);
        self.reset_theme_layout();
    }

    pub(crate) fn reset_theme_layout(&mut self) {
        self.reset_strip_geometry();
        self.process_motion.clear();
        self.proc_expand_anim = None;
        if self.port_expand_anim.take().is_some() {
            self.port_display_cache_key = None;
        }
        self.list_scroll.reset();
        self.memory_scroll_width = None;
        self.drawer_scroll.reset();
        self.perf_nav_scroll.reset();
        self.tab_fade = 1.0;
        self.settings_enter = 1.;
        #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
        {
            self.page_motion = None;
        }
        self.layout_cache_key = None;
        self.perf_compact = false;
        self.col_menu_open = false;
        self.settings_reveal_rules = false;
        #[cfg(feature = "theme-fluent")]
        if self.is_fluent() {
            self.fluent.on_theme_changed();
        }
        #[cfg(feature = "theme-neutral")]
        {
            self.neutral.on_theme_changed();
            self.proc_cache_key = None;
        }
    }

    pub fn set_accent_color(&mut self, accent: AccentColor) {
        if accent != AccentColor::Custom && self.is_input_focused(FocusedInput::CustomAccent) {
            self.clear_text_focus();
        }
        self.accent_color = accent;
        self.theme = Theme::for_theme(
            self.theme.id,
            self.theme.mode,
            accent,
            self.custom_accent_hex,
        );
    }

    pub fn set_custom_accent(&mut self, accent: AccentColor, custom_hex: Option<u32>) {
        self.accent_color = accent;
        self.custom_accent_hex = custom_hex;
        if let Some(hex) = custom_hex {
            self.custom_accent_input = format!("#{hex:06X}");
        }
        self.theme = Theme::for_theme(self.theme.id, self.theme.mode, accent, custom_hex);
    }

    // These offsets are measured in DIPs. After reflow they belong to the old
    // layout; only selection changes within the same layout should animate.
    pub(crate) fn reset_strip_geometry(&mut self) {
        self.gliders = Default::default();
        self.nav_glider_x = None;
        self.nav_glider_w = None;
        self.perf_glider_x = None;
        self.perf_glider_w = None;
        self.settings_glider_index = None;
        self.svc_tab_glider_x = None;
        self.svc_tab_glider_w = None;
        self.filter_underline_x = None;
        self.filter_underline_w = None;
    }

    pub fn set_font_scale_pct(&mut self, pct: u8) {
        let clamped = match pct {
            95 | 100 | 110 => pct,
            _ => 100,
        };
        if self.font_scale_pct != clamped {
            self.reset_strip_geometry();
        }
        self.font_scale_pct = clamped;
        self.painter.set_font_scale(clamped);
    }

    pub fn set_language(
        &mut self,
        setting: velt_core::i18n::Language,
        resolved: velt_core::i18n::ResolvedLang,
    ) {
        self.language = setting;
        self.reset_strip_geometry();
        self.perf_text_key = None;
        self.kpi_key = None;
        self.palette_cache.borrow_mut().revision = None;
        self.painter.set_language(resolved);
    }
}
