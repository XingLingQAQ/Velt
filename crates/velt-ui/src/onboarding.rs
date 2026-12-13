//! First-run 3-step minimalist onboarding wizard modal.
//!
//! Zero heap allocation in steady state: all copy comes from static i18n tables
//! and all state fields on `VeltUi` are `Copy`.

use super::*;
use velt_core::i18n::{Language, SUPPORTED_LANGUAGES};

pub const ONBOARDING_STEP_COUNT: u8 = 3;

impl VeltUi {
    /// Opens the 3-step onboarding modal at Step 1.
    pub fn open_onboarding(&mut self) {
        self.context_menu.open = false;
        self.col_menu_open = false;
        self.clear_text_focus();
        self.hotkey_recording = false;
        self.hotkey_recording_slot = None;
        self.onboarding_open = true;
        self.onboarding_step = 0;
        self.overlay.stop = 0;
        self.overlay.onboarding_focus_visible = false;
    }

    /// Closes the onboarding modal and resets step state.
    pub fn close_onboarding(&mut self) {
        self.onboarding_open = false;
        self.onboarding_step = 0;
        self.overlay.stop = 0;
        self.overlay.onboarding_focus_visible = false;
    }

    /// Hides the onboarding keyboard focus ring after mouse interaction.
    pub fn clear_onboarding_focus_ring(&mut self) {
        self.overlay.onboarding_focus_visible = false;
    }

    /// Returns whether the onboarding keyboard focus ring is currently visible.
    pub fn onboarding_focus_ring_visible(&self) -> bool {
        self.onboarding_open && self.overlay.onboarding_focus_visible
    }

    /// Advances to the next onboarding step, or closes and returns `true` if already on the final step.
    pub fn onboarding_next_step(&mut self) -> bool {
        if self.onboarding_step + 1 < ONBOARDING_STEP_COUNT {
            self.onboarding_step += 1;
            self.overlay.stop = 0;
            false
        } else {
            self.close_onboarding();
            true
        }
    }

    /// Moves back one onboarding step when on Step 2 or Step 3.
    pub fn onboarding_prev_step(&mut self) {
        if self.onboarding_step > 0 {
            self.onboarding_step -= 1;
            self.overlay.stop = 0;
        }
    }

    pub(crate) fn onboarding_stop_count(&self) -> usize {
        match self.onboarding_step {
            0 => 1 + SUPPORTED_LANGUAGES.len() + 3 + 2,
            1 => 2 + 3 + 1 + 3,
            _ => 1 + 1 + 3 + 3,
        }
    }

    pub(crate) fn onboarding_stop_action(&self, i: usize) -> UiAction {
        use UiAction as A;
        match self.onboarding_step {
            0 => {
                let lang_count = 1 + SUPPORTED_LANGUAGES.len();
                if i == 0 {
                    A::SetLanguage(Language::Auto)
                } else if i < lang_count {
                    A::SetLanguage(SUPPORTED_LANGUAGES[i - 1].lang)
                } else {
                    match i - lang_count {
                        0 => A::SetThemeFollowSystem,
                        1 => A::SetThemeDark(false),
                        2 => A::SetThemeDark(true),
                        3 => A::SkipOnboarding,
                        4 => A::OnboardingNextStep,
                        _ => A::None,
                    }
                }
            }
            1 => match i {
                0 => A::SetDefaultRunAsAdmin(false),
                1 => A::SetDefaultRunAsAdmin(true),
                2 => A::SetAutostartStrategy(0),
                3 => A::SetAutostartStrategy(1),
                4 => A::SetAutostartStrategy(2),
                5 => A::ToggleIfeo,
                6 => A::SkipOnboarding,
                7 => A::OnboardingPrevStep,
                8 => A::OnboardingNextStep,
                _ => A::None,
            },
            _ => match i {
                0 => A::ToggleFloatingPill,
                1 => A::ToggleTaskbarDisplay,
                2 => A::SetSampleInterval(500),
                3 => A::SetSampleInterval(1000),
                4 => A::SetSampleInterval(2000),
                5 => A::SkipOnboarding,
                6 => A::OnboardingPrevStep,
                7 => A::CompleteOnboarding,
                _ => A::None,
            },
        }
    }

    #[inline(never)]
    pub(crate) fn draw_onboarding_modal(&mut self) {
        let t = self.theme;
        let i18n = velt_core::i18n::strings();
        let ob = &i18n.onboarding;
        let ss = &i18n.ui_settings;

        let card_w = 608.0_f32.min((self.width - 48.0).max(360.0));
        let card_h = 432.0_f32.min((self.height - 48.0).max(340.0));
        let card = widgets::draw_modal_card(
            &self.painter,
            &t,
            &mut self.hit_regions,
            Rect::new(0.0, 0.0, self.width, self.height),
            (card_w, card_h),
            0.38,
            UiAction::None,
        );

        let pad_x = 24.0;
        let inner_x = card.x + pad_x;
        let inner_w = card.w - pad_x * 2.0;

        // Header: subtle brand mark + welcome label + step title + subtitle
        let badge_r = Rect::new(inner_x, card.y + 22.0, 28.0, 28.0);
        self.draw_velt_four_bar_badge(badge_r);
        self.painter.draw_text(
            ob.welcome_badge,
            Rect::new(inner_x + 38.0, card.y + 26.0, inner_w - 38.0, 20.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );

        let (step_title, step_subtitle, step_indicator) = match self.onboarding_step {
            0 => (ob.step1_title, ob.step1_subtitle, ob.step_indicator_1),
            1 => (ob.step2_title, ob.step2_subtitle, ob.step_indicator_2),
            _ => (ob.step3_title, ob.step3_subtitle, ob.step_indicator_3),
        };

        self.painter.draw_text(
            step_title,
            Rect::new(inner_x, card.y + 58.0, inner_w, 24.0),
            FontStyle::Brand,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            step_subtitle,
            Rect::new(inner_x, card.y + 84.0, inner_w, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );

        // Content card area
        let content_top = card.y + 114.0;
        let footer_h = 62.0;
        let footer_y = card.y + card.h - footer_h;

        match self.onboarding_step {
            0 => self.draw_onboarding_step_1(inner_x, content_top, inner_w),
            1 => self.draw_onboarding_step_2(inner_x, content_top, inner_w),
            _ => self.draw_onboarding_step_3(inner_x, content_top, inner_w),
        }

        // Footer divider
        self.painter.draw_line(
            card.x + 1.0,
            footer_y,
            card.x + card.w - 1.0,
            footer_y,
            1.0,
            &t.border,
        );

        // Footer controls
        let btn_h = 32.0;
        let btn_y = footer_y + (footer_h - btn_h) * 0.5;
        let allow_hover = !self.close_modal_open;

        // Left: Skip
        let skip_w = 76.0;
        let skip_r = Rect::new(inner_x, btn_y, skip_w, btn_h);
        self.draw_outline_btn_inner(
            skip_r,
            ob.btn_skip,
            false,
            false,
            UiAction::SkipOnboarding,
            allow_hover,
            1.0,
            FontStyle::Small,
        );

        // Center: 3-dot progress bar + step indicator
        let dot_h = 6.0;
        let active_w = 20.0;
        let idle_w = 6.0;
        let dot_gap = 6.0;
        let dots_total_w = active_w + idle_w * 2.0 + dot_gap * 2.0;
        let text_w = 34.0;
        let group_w = dots_total_w + 10.0 + text_w;
        let mut dx = card.x + (card.w - group_w) * 0.5;
        let dy = footer_y + (footer_h - dot_h) * 0.5;
        for idx in 0..ONBOARDING_STEP_COUNT {
            let w = if idx == self.onboarding_step {
                active_w
            } else {
                idle_w
            };
            let color = if idx == self.onboarding_step {
                &t.accent
            } else if idx < self.onboarding_step {
                &t.text_3
            } else {
                &t.border_strong
            };
            self.painter
                .fill_rounded_rect(Rect::new(dx, dy, w, dot_h), dot_h * 0.5, color);
            dx += w + dot_gap;
        }
        self.painter.draw_text(
            step_indicator,
            Rect::new(dx + 4.0, footer_y, text_w, footer_h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );

        // Right: Back (steps 2-3) + Next / Get Started
        let is_last = self.onboarding_step + 1 >= ONBOARDING_STEP_COUNT;
        let primary_label = if is_last {
            ob.btn_get_started
        } else {
            ob.btn_next
        };
        let primary_w = if is_last { 112.0 } else { 88.0 };
        let primary_r = Rect::new(inner_x + inner_w - primary_w, btn_y, primary_w, btn_h);
        let primary_action = if is_last {
            UiAction::CompleteOnboarding
        } else {
            UiAction::OnboardingNextStep
        };
        self.draw_primary_btn_inner(primary_r, primary_label, primary_action, allow_hover, 1.0);

        if self.onboarding_step > 0 {
            let back_w = 78.0;
            let back_r = Rect::new(primary_r.x - 8.0 - back_w, btn_y, back_w, btn_h);
            self.draw_outline_btn_inner(
                back_r,
                ob.btn_back,
                false,
                false,
                UiAction::OnboardingPrevStep,
                allow_hover,
                1.0,
                FontStyle::Small,
            );
        }

        let _ = ss;
    }

    fn draw_onboarding_step_1(&mut self, x: f32, y: f32, w: f32) {
        let i18n = velt_core::i18n::strings();
        let ob = &i18n.onboarding;
        let ss = &i18n.ui_settings;
        let row_h = 84.0;
        let shell = Rect::new(x, y + 30.0, w, row_h * 2.0);
        self.draw_onboarding_card_shell(shell);

        const MAX_LANG_OPTIONS: usize = 8;
        let mut lang_opts: [(&str, bool, UiAction); MAX_LANG_OPTIONS] =
            std::array::from_fn(|_| ("", false, UiAction::SetLanguage(Language::Auto)));
        lang_opts[0] = (
            ss.lang_follow_system,
            self.language == Language::Auto,
            UiAction::SetLanguage(Language::Auto),
        );
        let mut lang_count = 1usize;
        for meta in SUPPORTED_LANGUAGES {
            if lang_count < MAX_LANG_OPTIONS {
                lang_opts[lang_count] = (
                    meta.native_name,
                    self.language == meta.lang,
                    UiAction::SetLanguage(meta.lang),
                );
                lang_count += 1;
            }
        }

        let ctrl_w = 276.0_f32.min((w - 220.0).max(180.0));
        let c1 = self.draw_onboarding_row(
            shell.x,
            shell.y,
            shell.w,
            row_h,
            false,
            ob.row_language_title,
            ob.row_language_desc,
            None,
            (ctrl_w, 30.0),
        );
        self.draw_onboarding_segmented(c1, &lang_opts[..lang_count]);

        let c2 = self.draw_onboarding_row(
            shell.x,
            shell.y + row_h,
            shell.w,
            row_h,
            true,
            ob.row_theme_title,
            ob.row_theme_desc,
            None,
            (ctrl_w, 30.0),
        );
        self.draw_onboarding_segmented(
            c2,
            &[
                (
                    ob.theme_system,
                    self.theme_follow_system,
                    UiAction::SetThemeFollowSystem,
                ),
                (
                    ob.theme_light,
                    !self.theme_follow_system && self.theme.mode == ThemeMode::Light,
                    UiAction::SetThemeDark(false),
                ),
                (
                    ob.theme_dark,
                    !self.theme_follow_system && self.theme.mode == ThemeMode::Dark,
                    UiAction::SetThemeDark(true),
                ),
            ],
        );
    }

    fn draw_onboarding_step_2(&mut self, x: f32, y: f32, w: f32) {
        let i18n = velt_core::i18n::strings();
        let ob = &i18n.onboarding;
        let ss = &i18n.ui_settings;
        let row_h = 74.0;
        let row3_h = if self.is_elevated { 74.0 } else { 84.0 };
        let shell = Rect::new(x, y, w, row_h * 2.0 + row3_h);
        self.draw_onboarding_card_shell(shell);

        let perm_w = 212.0_f32.min((w - 220.0).max(160.0));
        let c1 = self.draw_onboarding_row(
            shell.x,
            shell.y,
            shell.w,
            row_h,
            false,
            ob.row_default_perm_title,
            ob.row_default_perm_desc,
            None,
            (perm_w, 30.0),
        );
        self.draw_onboarding_segmented(
            c1,
            &[
                (
                    ss.perm_standard,
                    !self.default_run_as_admin,
                    UiAction::SetDefaultRunAsAdmin(false),
                ),
                (
                    ss.perm_admin,
                    self.default_run_as_admin,
                    UiAction::SetDefaultRunAsAdmin(true),
                ),
            ],
        );

        let auto_strategy = if matches!(self.elevated_autostart, AutostartState::Enabled) {
            2u8
        } else if matches!(self.launch_at_startup, AutostartState::Enabled) {
            1u8
        } else {
            0u8
        };
        let auto_w = 296.0_f32.min((w - 200.0).max(196.0));
        let c2 = self.draw_onboarding_row(
            shell.x,
            shell.y + row_h,
            shell.w,
            row_h,
            true,
            ob.row_autostart_title,
            ob.row_autostart_desc,
            None,
            (auto_w, 30.0),
        );
        self.draw_onboarding_segmented(
            c2,
            &[
                (
                    ss.autostart_off,
                    auto_strategy == 0,
                    UiAction::SetAutostartStrategy(0),
                ),
                (
                    ss.autostart_standard,
                    auto_strategy == 1,
                    UiAction::SetAutostartStrategy(1),
                ),
                (
                    ss.autostart_admin,
                    auto_strategy == 2,
                    UiAction::SetAutostartStrategy(2),
                ),
            ],
        );

        let admin_hint = (!self.is_elevated).then_some(ob.row_ifeo_admin_hint);
        let c3 = self.draw_onboarding_row(
            shell.x,
            shell.y + row_h * 2.0,
            shell.w,
            row3_h,
            true,
            ob.row_ifeo_title,
            ob.row_ifeo_desc,
            admin_hint,
            (32.0, 18.0),
        );
        self.draw_pill_switch(c3, self.ifeo_enabled, UiAction::ToggleIfeo);
    }

    fn draw_onboarding_step_3(&mut self, x: f32, y: f32, w: f32) {
        let i18n = velt_core::i18n::strings();
        let ob = &i18n.onboarding;
        let ss = &i18n.ui_settings;
        let row_h = 76.0;
        let shell = Rect::new(x, y, w, row_h * 3.0);
        self.draw_onboarding_card_shell(shell);

        let c1 = self.draw_onboarding_row(
            shell.x,
            shell.y,
            shell.w,
            row_h,
            false,
            ob.row_floating_pill_title,
            ob.row_floating_pill_desc,
            None,
            (32.0, 18.0),
        );
        self.draw_pill_switch(c1, self.floating_pill_enabled, UiAction::ToggleFloatingPill);

        let c2 = self.draw_onboarding_row(
            shell.x,
            shell.y + row_h,
            shell.w,
            row_h,
            true,
            ob.row_taskbar_capsule_title,
            ob.row_taskbar_capsule_desc,
            None,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c2,
            self.taskbar_display_enabled,
            UiAction::ToggleTaskbarDisplay,
        );

        let rate_w = 212.0_f32.min((w - 220.0).max(160.0));
        let c3 = self.draw_onboarding_row(
            shell.x,
            shell.y + row_h * 2.0,
            shell.w,
            row_h,
            true,
            ob.row_refresh_interval_title,
            ob.row_refresh_interval_desc,
            None,
            (rate_w, 30.0),
        );
        self.draw_onboarding_segmented(
            c3,
            &[
                (
                    ss.interval_05s,
                    self.sample_interval_ms <= 500,
                    UiAction::SetSampleInterval(500),
                ),
                (
                    ss.interval_10s,
                    self.sample_interval_ms > 500 && self.sample_interval_ms < 2000,
                    UiAction::SetSampleInterval(1000),
                ),
                (
                    ss.interval_20s,
                    self.sample_interval_ms >= 2000,
                    UiAction::SetSampleInterval(2000),
                ),
            ],
        );
    }

    fn draw_onboarding_card_shell(&self, rect: Rect) {
        let t = self.theme;
        let fill = if t.mode == ThemeMode::Dark {
            t.subtle
        } else {
            t.panel
        };
        self.painter.fill_rounded_rect(rect, 10.0, &fill);
        self.painter.stroke_rounded_rect(rect, 10.0, 1.0, &t.border);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_onboarding_row(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        divider: bool,
        title: &str,
        desc: &str,
        hint: Option<&str>,
        control_size: (f32, f32),
    ) -> Rect {
        let t = self.theme;
        let pad_x = 16.0;
        if divider {
            self.painter
                .draw_line(x + pad_x, y, x + w - pad_x, y, 1.0, &t.border);
        }
        let text_w = (w - pad_x * 2.0 - control_size.0 - 16.0).max(80.0);
        if let Some(hint_text) = hint {
            let block_h = 54.0;
            let ty = y + (h - block_h) * 0.5;
            self.painter.draw_text(
                title,
                Rect::new(x + pad_x, ty, text_w, 19.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                desc,
                Rect::new(x + pad_x, ty + 20.0, text_w, 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
            self.painter.draw_text(
                hint_text,
                Rect::new(x + pad_x, ty + 37.0, text_w, 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        } else {
            let block_h = 38.0;
            let ty = y + (h - block_h) * 0.5;
            self.painter.draw_text(
                title,
                Rect::new(x + pad_x, ty, text_w, 20.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                desc,
                Rect::new(x + pad_x, ty + 21.0, text_w, 17.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
        }
        Rect::new(
            x + w - pad_x - control_size.0,
            y + (h - control_size.1) * 0.5,
            control_size.0,
            control_size.1,
        )
    }

    fn draw_onboarding_segmented(&mut self, r: Rect, items: &[(&str, bool, UiAction)]) {
        if items.is_empty() {
            return;
        }
        let t = self.theme;
        let track_bg = if t.mode == ThemeMode::Dark {
            t.sidebar
        } else {
            D2D1_COLOR_F {
                r: 0xF1 as f32 / 255.0,
                g: 0xF3 as f32 / 255.0,
                b: 0xF5 as f32 / 255.0,
                a: 1.0,
            }
        };
        self.painter.fill_rounded_rect(r, 7.0, &track_bg);
        self.painter.stroke_rounded_rect(r, 7.0, 1.0, &t.border);

        let pad = 2.5;
        let gap = 2.0;
        let n = items.len() as f32;
        let item_w = ((r.w - pad * 2.0 - gap * (n - 1.0)) / n).max(20.0);
        let item_h = (r.h - pad * 2.0).max(16.0);
        let allow_hover = !self.close_modal_open;

        for (i, (label, selected, action)) in items.iter().enumerate() {
            let ir = Rect::new(
                r.x + pad + i as f32 * (item_w + gap),
                r.y + pad,
                item_w,
                item_h,
            );
            let hovered = allow_hover && ir.contains(self.hover_pos.0, self.hover_pos.1);
            if *selected {
                self.painter.fill_rounded_rect(ir, 5.5, &t.panel);
                self.painter.stroke_rounded_rect(ir, 5.5, 1.0, &t.border);
            } else if hovered {
                self.painter.fill_rounded_rect(ir, 5.5, &t.hover);
            }
            self.painter.draw_text(
                label,
                ir,
                FontStyle::Small,
                TextAlign::Center,
                if *selected { &t.text_1 } else { &t.text_2 },
            );
            self.push_hit(ir, action.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboarding_state_machine_forward_back_skip_and_complete() -> windows_core::Result<()> {
        let mut ui = VeltUi::new(96)?;
        assert!(!ui.onboarding_open);
        assert!(!ui.any_overlay_open());

        ui.open_onboarding();
        assert!(ui.onboarding_open);
        assert_eq!(ui.onboarding_step, 0);
        assert!(ui.any_overlay_open());
        assert!(ui.swallow_overlay_char('x'));

        // Back on step 0 is a no-op.
        ui.onboarding_prev_step();
        assert_eq!(ui.onboarding_step, 0);

        // Advance through steps 1 -> 2 -> 3.
        assert!(!ui.onboarding_next_step());
        assert_eq!(ui.onboarding_step, 1);
        assert!(ui.onboarding_open);

        assert!(!ui.onboarding_next_step());
        assert_eq!(ui.onboarding_step, 2);
        assert!(ui.onboarding_open);

        // Back from step 3 -> step 2 -> step 3.
        ui.onboarding_prev_step();
        assert_eq!(ui.onboarding_step, 1);
        assert!(!ui.onboarding_next_step());
        assert_eq!(ui.onboarding_step, 2);

        // Next on final step completes and closes onboarding.
        assert!(ui.onboarding_next_step());
        assert!(!ui.onboarding_open);
        assert_eq!(ui.onboarding_step, 0);
        assert!(!ui.any_overlay_open());

        // Re-opening and pressing Esc returns SkipOnboarding.
        ui.open_onboarding();
        assert_eq!(ui.overlay_key(27, false), Some(UiAction::SkipOnboarding));
        ui.close_onboarding();
        assert!(!ui.onboarding_open);
        assert!(!ui.any_overlay_open());
        Ok(())
    }

    #[test]
    fn onboarding_focus_ring_is_hidden_on_open_and_mouse_click_but_shown_on_keyboard_nav()
    -> windows_core::Result<()> {
        let mut ui = VeltUi::new(96)?;
        ui.open_onboarding();
        assert!(!ui.onboarding_focus_ring_visible());
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::None));
        assert_eq!(ui.overlay_key(32, false), Some(UiAction::None));

        // Pressing Tab reveals keyboard focus on stop 0 ("Follow System").
        assert_eq!(ui.overlay_key(9, false), Some(UiAction::None));
        assert!(ui.onboarding_focus_ring_visible());
        assert_eq!(ui.overlay.stop, 0);
        assert_eq!(
            ui.overlay_key(13, false),
            Some(UiAction::SetLanguage(Language::Auto))
        );

        // Arrow Right advances focus and keeps keyboard focus visible.
        assert_eq!(ui.overlay_key(0x27, false), Some(UiAction::None));
        assert!(ui.onboarding_focus_ring_visible());
        assert_eq!(ui.overlay.stop, 1);
        assert_eq!(
            ui.overlay_key(32, false),
            Some(UiAction::SetLanguage(SUPPORTED_LANGUAGES[0].lang))
        );

        // Mouse click hides the keyboard focus ring and disables Enter/Space activation until Tab/Arrows.
        ui.clear_onboarding_focus_ring();
        assert!(!ui.onboarding_focus_ring_visible());
        assert_eq!(ui.overlay_key(13, false), Some(UiAction::None));

        // Shift+Tab reveals keyboard focus on the last stop ("Next").
        assert_eq!(ui.overlay_key(9, true), Some(UiAction::None));
        assert!(ui.onboarding_focus_ring_visible());
        assert_eq!(ui.overlay.stop, ui.onboarding_stop_count() - 1);
        assert_eq!(
            ui.overlay_key(13, false),
            Some(UiAction::OnboardingNextStep)
        );
        Ok(())
    }
}
