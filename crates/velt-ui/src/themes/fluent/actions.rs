//! Theme-navigation actions shared by the Fluent frame and the Neutral frame.
//!
//! Compiled whenever either Fluent or Neutral is enabled so Neutral builds can
//! handle `UiAction::Fluent*` / `Neutral*` navigation without pulling in the
//! Fluent frame renderer.

use std::sync::Arc;

use crate::themes::shared::tokens::NAV_MINIMAL_W;
use crate::{UiAction, VeltUi};

impl VeltUi {
    pub fn apply_fluent_action(&mut self, action: &UiAction) {
        match action {
            UiAction::FluentToggleNav => {
                #[cfg(feature = "theme-neutral")]
                if self.is_neutral() {
                    self.neutral.toggle_nav(self.width);
                    return;
                }
                if self.width < NAV_MINIMAL_W {
                    self.fluent.overlay_nav = !self.fluent.overlay_nav;
                } else {
                    let wide = self.fluent.nav_is_wide(self.width);
                    self.fluent.nav_wide = Some(!wide);
                }
            }
            UiAction::FluentCloseOverlayNav => {
                self.fluent.overlay_nav = false;
                #[cfg(feature = "theme-neutral")]
                if self.is_neutral() {
                    self.neutral.close_overlay();
                }
            }
            UiAction::FluentServiceView(v) => {
                self.fluent.service_view = (*v).min(3);
            }
            UiAction::FluentSelectService(name) => {
                self.fluent.selected_service = Some(Arc::clone(name));
            }
            UiAction::FluentPortsScope(v) => {
                self.fluent.ports_scope = (*v).min(2);
                self.reset_scroll();
            }
            UiAction::FluentPortsProto(v) => {
                self.fluent.ports_proto = (*v).min(2);
                self.reset_scroll();
            }
            UiAction::FluentSettingsCat(idx) => {
                if !(self.is_fluent() || self.is_neutral()) {
                    return;
                }
                self.fluent.settings_cat =
                    Some((*idx).min(crate::tabs::settings::SETTINGS_CATEGORY_COUNT - 1));
                self.fluent.settings_anim = 0.0;
                self.fluent.settings_dir = 1.0;
                self.settings_reveal_rules = false;
                self.settings_search.clear();
                self.list_scroll.reset();
            }
            UiAction::FluentSettingsHome => {
                if !(self.is_fluent() || self.is_neutral()) {
                    return;
                }
                self.fluent.settings_cat = None;
                self.fluent.settings_anim = 0.0;
                self.fluent.settings_dir = -1.0;
                self.settings_reveal_rules = false;
                self.settings_search.clear();
                self.list_scroll.reset();
            }
            _ => {}
        }
    }
}
