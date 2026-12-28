//! Neutral theme transient UI state (sidebar fold, page/section motion,
//! batch selection, local column visibility). Kept out of paper builds.

use crate::tabs::settings::SETTINGS_CATEGORY_COUNT;
use crate::themes::shared::tokens::cubic_bezier;

#[allow(dead_code)]
pub(crate) struct NeutralState {
    /// `None` = automatic (expanded on wide windows), `Some` = user picked.
    pub nav_wide: Option<bool>,
    pub nav_w: f32,
    pub nav_init: bool,
    pub overlay_nav: bool,
    /// 0..1 open progress of the narrow-window navigation overlay.
    pub overlay_anim: f32,
    /// 0..1 entrance progress of the active page (fade + 12px rise).
    pub page_anim: f32,
    /// 0..1 entrance progress of the active settings category group.
    pub settings_anim: f32,
    pub last_settings_cat: usize,
    pub last_settings_find: bool,
    /// Animated Y offset of the Neutral settings category rail glider.
    pub settings_glider_y: f32,
    pub settings_glider_init: bool,
    /// 0..1 entrance progress of the Performance lower cards after metric change.
    pub perf_anim: f32,
    pub last_perf_metric: u8,
    /// 0..1 entrance progress of the batch action toolbar.
    pub batch_anim: f32,
    /// Columns hidden by the user in the Processes table (`cpu/mem/disk/net/gpu` bits).
    pub cols_off: u8,
    /// Rect of the "Columns" button (used to anchor the column visibility menu).
    pub cols_anchor: crate::painter::Rect,
    /// Sort metric of the current Processes table (for menu disabled state).
    pub cols_sort: velt_state::SortColumn,
    /// Checked process rows for the batch toolbar: `(pid, create_time)`.
    pub checked: Vec<(u32, i64)>,
}

impl NeutralState {
    pub fn new() -> Self {
        Self {
            nav_wide: None,
            nav_w: 0.0,
            nav_init: false,
            overlay_nav: false,
            overlay_anim: 0.0,
            page_anim: 1.0,
            settings_anim: 1.0,
            last_settings_cat: usize::MAX,
            last_settings_find: false,
            settings_glider_y: 0.0,
            settings_glider_init: false,
            perf_anim: 1.0,
            last_perf_metric: 0xFF,
            batch_anim: 0.0,
            cols_off: 0,
            cols_anchor: crate::painter::Rect::default(),
            cols_sort: velt_state::SortColumn::Memory,
            checked: Vec::new(),
        }
    }

    pub fn is_minimal(width: f32) -> bool {
        width < super::tokens::NAV_MINIMAL_W
    }

    pub fn nav_is_wide(&self, width: f32) -> bool {
        if Self::is_minimal(width) {
            return false;
        }
        self.nav_wide
            .unwrap_or(width >= super::tokens::NAV_AUTO_WIDE_W)
    }

    pub fn nav_target_w(&self, width: f32) -> f32 {
        if Self::is_minimal(width) {
            0.0
        } else if self.nav_is_wide(width) {
            super::tokens::NAV_WIDE
        } else {
            super::tokens::NAV_COMPACT
        }
    }

    #[cfg_attr(not(feature = "theme-fluent"), allow(dead_code))]
    pub fn toggle_nav(&mut self, width: f32) {
        if Self::is_minimal(width) {
            self.overlay_nav = !self.overlay_nav;
        } else {
            let wide = self.nav_is_wide(width);
            self.nav_wide = Some(!wide);
        }
    }

    #[cfg_attr(not(feature = "theme-fluent"), allow(dead_code))]
    pub fn close_overlay(&mut self) {
        self.overlay_nav = false;
    }

    pub fn on_tab_changed(&mut self) {
        self.page_anim = 0.0;
        self.overlay_nav = false;
        self.overlay_anim = 0.0;
        self.batch_anim = 0.0;
        self.checked.clear();
    }

    pub fn on_theme_changed(&mut self) {
        self.page_anim = 1.0;
        self.nav_init = false;
        self.nav_w = 0.0;
        self.overlay_nav = false;
        self.overlay_anim = 0.0;
        self.settings_anim = 1.0;
        self.last_settings_cat = usize::MAX;
        self.settings_glider_init = false;
        self.perf_anim = 1.0;
        self.last_perf_metric = 0xFF;
        self.batch_anim = 0.0;
    }

    pub fn tick(&mut self, dt: f32, width: f32) -> bool {
        let mut active = false;
        let target = self.nav_target_w(width);
        if !self.nav_init {
            self.nav_w = target;
            self.nav_init = true;
        } else if (self.nav_w - target).abs() > 0.4 {
            // ~0.3s sidebar width animation (ease-out approximation).
            let k = 1.0 - (-14.0 * dt).exp();
            self.nav_w += (target - self.nav_w) * k;
            if (self.nav_w - target).abs() <= 0.4 {
                self.nav_w = target;
            }
            active = true;
        }
        if self.page_anim < 1.0 {
            self.page_anim = (self.page_anim + dt / 0.30).min(1.0);
            active = true;
        }
        if self.settings_anim < 1.0 {
            self.settings_anim = (self.settings_anim + dt / 0.30).min(1.0);
            active = true;
        }
        if self.settings_glider_init && self.last_settings_cat < SETTINGS_CATEGORY_COUNT {
            let gy_target = self.last_settings_cat as f32 * 36.0;
            if (self.settings_glider_y - gy_target).abs() > 0.3 {
                let k = 1.0 - (-18.0 * dt).exp();
                self.settings_glider_y += (gy_target - self.settings_glider_y) * k;
                if (self.settings_glider_y - gy_target).abs() <= 0.3 {
                    self.settings_glider_y = gy_target;
                }
                active = true;
            }
        }
        if self.perf_anim < 1.0 {
            self.perf_anim = (self.perf_anim + dt / 0.30).min(1.0);
            active = true;
        }
        let overlay_target = if self.overlay_nav { 1.0 } else { 0.0 };
        if (self.overlay_anim - overlay_target).abs() > 0.002 {
            let k = 1.0 - (-18.0 * dt).exp();
            self.overlay_anim += (overlay_target - self.overlay_anim) * k;
            if (self.overlay_anim - overlay_target).abs() <= 0.002 {
                self.overlay_anim = overlay_target;
            }
            active = true;
        }
        let batch_target = if self.checked.is_empty() { 0.0 } else { 1.0 };
        if (self.batch_anim - batch_target).abs() > 0.002 {
            let k = 1.0 - (-16.0 * dt).exp();
            self.batch_anim += (batch_target - self.batch_anim) * k;
            if (self.batch_anim - batch_target).abs() <= 0.002 {
                self.batch_anim = batch_target;
            }
            active = true;
        }
        active
    }

    pub(crate) fn is_animating(&self) -> bool {
        let glider_busy = self.settings_glider_init
            && self.last_settings_cat < SETTINGS_CATEGORY_COUNT
            && (self.settings_glider_y - self.last_settings_cat as f32 * 36.0).abs() > 0.3;
        self.page_anim < 0.998
            || self.settings_anim < 0.998
            || glider_busy
            || self.perf_anim < 0.998
            || (self.overlay_anim > 0.002 && self.overlay_nav)
            || (!self.checked.is_empty() && self.batch_anim < 0.998)
    }
}

/// Prototype `EASE = [0.16, 1, 0.3, 1]`.
pub(crate) fn ease(x: f32) -> f32 {
    cubic_bezier(0.16, 1.0, 0.3, 1.0, x)
}
