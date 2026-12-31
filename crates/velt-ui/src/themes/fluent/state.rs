//! Transient UI state for the Fluent theme (navigation fold, page transition,
//! dialog entrance, local filters). Kept in one struct so paper-only builds
//! compile none of it.

use std::sync::Arc;
use std::time::{Duration, Instant};
use velt_state::SortColumn;

use crate::motion::{Ease, Tween};
use crate::themes::ThemeStyle;

use crate::{ActiveTab, step_toward};

#[allow(dead_code)]
pub(crate) struct FluentState {
    /// `None` = automatic (expanded on wide windows), `Some` = user choice.
    pub nav_wide: Option<bool>,
    pub nav_w: f32,
    pub nav_init: bool,
    pub nav_ind_y: Option<f32>,
    pub nav_ind_target: f32,
    pub overlay_nav: bool,
    /// 0..1 entrance progress of the current dialog (scale 1.05 -> 1).
    pub dialog_anim: f32,
    /// Selected row on the services page.
    pub selected_service: Option<Arc<str>>,
    /// Services selector bar: 0 all, 1 running, 2 stopped, 3 needs attention.
    pub service_view: u8,
    /// Ports page tab: 0 ports, 1 file locks.
    pub ports_mode: u8,
    /// Ports exposure filter: 0 any, 1 network, 2 this PC.
    pub ports_scope: u8,
    pub ports_proto: u8,
    /// Visible listening-port indices (warmed, no per-frame allocation).
    pub port_indices: Vec<usize>,
    pub port_rev: Option<u64>,
    pub port_keys: Vec<Option<Arc<crate::PortKey>>>,
    pub group_names: Vec<Option<Arc<str>>>,
    /// Display rows: (is_group_header, port_index, group_count, expanded).
    pub port_rows: Vec<(bool, usize, usize, bool)>,
    /// Settings: `None` = category home, `Some(idx)` = category detail page.
    pub settings_cat: Option<usize>,
    pub settings_anim: f32,
    pub settings_dir: f32,
    /// Hovered settings category card / row.
    pub settings_hover: Option<usize>,
    /// 0..1 progress of the memory cleaner button press feedback.
    pub mem_clean_flash: f32,
    sort_chevron: Option<(SortColumn, Tween)>,
}

#[cfg_attr(not(feature = "theme-fluent"), allow(dead_code))]
impl FluentState {
    pub fn new() -> Self {
        Self {
            nav_wide: None,
            nav_w: 0.0,
            nav_init: false,
            nav_ind_y: None,
            nav_ind_target: 0.0,
            overlay_nav: false,
            dialog_anim: 1.0,
            selected_service: None,
            service_view: 0,
            ports_mode: 0,
            ports_scope: 0,
            ports_proto: 0,
            port_indices: Vec::new(),
            port_rev: None,
            port_keys: Vec::new(),
            group_names: Vec::new(),
            port_rows: Vec::new(),
            settings_cat: None,
            settings_anim: 1.0,
            settings_dir: 1.0,
            settings_hover: None,
            mem_clean_flash: 0.0,
            sort_chevron: None,
        }
    }

    pub fn on_tab_changed(&mut self, _tab: ActiveTab) {
        self.sort_chevron = None;
        self.overlay_nav = false;
        self.dialog_anim = 1.0;
        self.mem_clean_flash = 0.0;
    }

    pub fn on_theme_changed(&mut self) {
        self.sort_chevron = None;
        self.nav_init = false;
        self.nav_ind_y = None;
        self.dialog_anim = 1.0;
        self.settings_anim = 1.0;
        self.overlay_nav = false;
    }

    pub(crate) fn sort_chevron_angle(
        &mut self,
        col: SortColumn,
        asc: bool,
        now: Instant,
        motion: bool,
    ) -> f32 {
        let target = if asc { 1.0 } else { 0.0 };
        let ease = Ease::for_style(ThemeStyle::Fluent);
        let duration = Duration::from_millis(160);
        let leg = match &mut self.sort_chevron {
            Some((prev, leg)) if *prev == col && motion => {
                leg.retarget(target, now, duration, ease);
                *leg
            }
            _ => Tween::new(target, target, now, Duration::ZERO, ease),
        };
        self.sort_chevron = Some((col, leg));
        leg.value(now) * std::f32::consts::PI
    }

    pub(crate) fn sort_chevron_moving(&self, now: Instant) -> bool {
        self.sort_chevron
            .is_some_and(|(_, leg)| leg.is_running(now))
    }

    pub fn nav_is_wide(&self, width: f32) -> bool {
        width >= crate::themes::shared::tokens::NAV_MINIMAL_W
            && self
                .nav_wide
                .unwrap_or(width >= crate::themes::shared::tokens::NAV_AUTO_WIDE_W)
    }

    pub fn nav_target_w(&self, width: f32) -> f32 {
        if width < crate::themes::shared::tokens::NAV_MINIMAL_W {
            0.0
        } else if self.nav_is_wide(width) {
            crate::themes::shared::tokens::NAV_WIDE
        } else {
            crate::themes::shared::tokens::NAV_COMPACT
        }
    }

    pub(crate) fn tick(&mut self, dt: f32, width: f32) -> bool {
        let mut active = false;
        let target = self.nav_target_w(width);
        if !self.nav_init {
            self.nav_w = target;
            self.nav_init = true;
        } else if step_toward(&mut self.nav_w, target, 1.0 - (-16.0 * dt).exp()) {
            active = true;
        }
        if let Some(y) = self.nav_ind_y.as_mut()
            && step_toward(y, self.nav_ind_target, 1.0 - (-18.0 * dt).exp())
        {
            active = true;
        }
        if self.dialog_anim < 1.0 {
            self.dialog_anim = (self.dialog_anim + dt / 0.25).min(1.0);
            active = true;
        }
        if self.settings_anim < 1.0 {
            self.settings_anim = (self.settings_anim + dt / 0.25).min(1.0);
            active = true;
        }
        if self.mem_clean_flash > 0.0 {
            self.mem_clean_flash = (self.mem_clean_flash - dt / 0.35).max(0.0);
            active = true;
        }
        active
    }

    pub(crate) fn is_animating(&self) -> bool {
        self.dialog_anim < 0.998
            || self.settings_anim < 0.998
            || self.mem_clean_flash > 0.0
            || self
                .nav_ind_y
                .is_some_and(|y| (y - self.nav_ind_target).abs() > 0.3)
    }
}
