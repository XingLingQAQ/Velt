//! Delayed tooltips for icon-only title controls. Moving between visible tools
//! in one pass keeps the tooltip open; leaving the group resets the delay.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use crate::painter::{FontStyle, Rect, TextAlign};
use crate::{UiAction, VeltUi};

const DELAY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Run,
    PickWindow,
    Pin,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TitleTooltip {
    tool: Tool,
    show_at: Option<Instant>,
}

impl VeltUi {
    fn title_tool_at_pointer(&self) -> Option<(Tool, Rect)> {
        let (x, y) = self.hover_pos;
        if self.mouse_down
            || self.window_spy_active
            || self.any_overlay_open()
            || self.col_menu_open
            || !self.header_rect.contains(x, y)
        {
            return None;
        }
        let hit = self
            .hit_regions
            .iter()
            .rfind(|hit| hit.rect.contains(x, y))?;
        let tool = match hit.action {
            UiAction::OpenRunModal => Tool::Run,
            UiAction::StartWindowSpy => Tool::PickWindow,
            UiAction::ToggleAlwaysOnTop => Tool::Pin,
            _ => return None,
        };
        Some((tool, hit.rect))
    }

    pub(crate) fn update_title_tooltip_at(&mut self, now: Instant) -> bool {
        let next = self.title_tool_at_pointer().map(|(tool, _)| tool);
        let old = self.title_tooltip;
        if old.map(|tip| tip.tool) == next {
            return false;
        }
        self.title_tooltip = next.map(|tool| TitleTooltip {
            tool,
            show_at: if old.is_some_and(|tip| tip.show_at.is_none_or(|t| now >= t)) {
                None
            } else {
                Some(now + DELAY)
            },
        });
        true
    }

    pub fn title_tooltip_pending(&self) -> bool {
        self.title_tooltip.is_some_and(|tip| tip.show_at.is_some())
    }

    pub(crate) fn tick_title_tooltip(&mut self, now: Instant) -> (bool, bool) {
        let Some(tip) = self.title_tooltip else {
            return (false, false);
        };
        if self.title_tool_at_pointer().map(|(tool, _)| tool) != Some(tip.tool) {
            self.title_tooltip = None;
            return (false, tip.show_at.is_none());
        }
        match tip.show_at {
            Some(at) if now < at => (true, false),
            Some(_) => {
                self.title_tooltip = Some(TitleTooltip {
                    show_at: None,
                    ..tip
                });
                (false, true)
            }
            None => (false, false),
        }
    }

    pub(crate) fn paint_title_tooltip(&mut self) {
        let Some(tip) = self.title_tooltip.filter(|tip| tip.show_at.is_none()) else {
            return;
        };
        let Some((tool, anchor)) = self
            .title_tool_at_pointer()
            .filter(|(tool, _)| *tool == tip.tool)
        else {
            self.title_tooltip = None;
            return;
        };
        let strings = velt_core::i18n::strings();
        let mut text = String::new();
        let label = match tool {
            Tool::Run => strings.ui_modals.run_title,
            Tool::PickWindow => strings.ui_settings.hk_hunter_desc,
            Tool::Pin if self.always_on_top => strings.app.settings_always_on_top_on,
            Tool::Pin => strings.ui_accessibility.win_pin,
        };
        let _ = text.write_str(label);
        if tool == Tool::PickWindow
            && let Some(hotkey) = self.hunter_hotkey
        {
            let _ = write!(text, " · {hotkey}");
        }
        let style = FontStyle::Small;
        let max_w = (self.width - 16.0).max(1.0);
        let w = (self.painter.measure_text_width(text.as_str(), style).ceil() + 24.0).min(max_w);
        let x = (anchor.x + (anchor.w - w) * 0.5)
            .round()
            .clamp(8.0, 8.0 + max_w - w);
        let h = (30.0 * self.painter.font_scale().max(1.0)).ceil();
        let y =
            (self.header_rect.y + self.header_rect.h + 4.0).min((self.height - h - 6.0).max(0.0));
        let r = Rect::new(x, y, w, h);
        let t = self.theme;
        let radius = if self.uses_left_nav() && !self.is_neutral() {
            4.0
        } else {
            8.0
        };
        if !t.high_contrast {
            self.painter.draw_shadow_rounded_rect(r, radius, 0.30);
        }
        self.painter.fill_rounded_rect(r, radius, &t.raised);
        self.painter
            .stroke_rounded_rect(r, radius, 1.0, &t.control_line);
        self.painter.draw_text(
            &text,
            Rect::new(x + 12.0, y, (w - 24.0).max(0.0), h),
            style,
            TextAlign::Center,
            &t.text_1,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_tooltip_waits_once_then_follows_the_adjacent_tool() {
        let mut ui = VeltUi::new(96).unwrap();
        ui.header_rect = Rect::new(0.0, 0.0, 900.0, 48.0);
        ui.push_hit(Rect::new(500.0, 8.0, 32.0, 32.0), UiAction::OpenRunModal);
        ui.push_hit(Rect::new(536.0, 8.0, 32.0, 32.0), UiAction::StartWindowSpy);
        ui.push_hit(Rect::new(500.0, 108.0, 32.0, 32.0), UiAction::OpenRunModal);
        let start = Instant::now();
        ui.hover_pos = (516.0, 24.0);
        assert!(ui.update_title_tooltip_at(start));
        assert_eq!(
            ui.tick_title_tooltip(start + Duration::from_millis(499)),
            (true, false)
        );
        assert_eq!(ui.tick_title_tooltip(start + DELAY), (false, true));
        assert_eq!(ui.tick_title_tooltip(start + DELAY), (false, false));
        ui.hover_pos = (552.0, 24.0);
        assert!(ui.update_title_tooltip_at(start + DELAY));
        assert!(matches!(
            ui.title_tooltip,
            Some(TitleTooltip {
                tool: Tool::PickWindow,
                show_at: None
            })
        ));
        ui.palette_open = true;
        assert_eq!(ui.tick_title_tooltip(start + DELAY), (false, true));
        assert!(ui.title_tooltip.is_none());
        ui.palette_open = false;
        ui.hover_pos = (516.0, 124.0);
        assert!(!ui.update_title_tooltip_at(start + DELAY));
        ui.hover_pos = (516.0, 24.0);
        assert!(ui.update_title_tooltip_at(start + DELAY));
        assert!(ui.title_tooltip_pending());
        ui.pointer_left();
        assert!(!ui.title_tooltip_pending());
    }
}
