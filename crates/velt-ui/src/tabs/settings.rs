//! Redesigned 6-section Settings page with live search, grouped cards,
//! 3-card theme picker (including Follow System), live floating widget preview stage,
//! 4 floating widget styles, taskbar/tray settings, monitoring presets & watchdog,
//! 4 global hotkey recorders, and system/config backup controls.

use std::fmt::Write as _;

use crate::painter::{FontStyle, Rect, TextAlign};
use crate::pill::{
    PillDisplayConfig, PillMetrics, PillStyle, draw_floating_pill_widget, pill_dimensions,
};
use crate::theme::{AccentColor, Theme, ThemeMode};
use crate::*;
use velt_core::{
    ByteUnit, CloseBehavior, FLOATING_SUPPORTED_METRICS, NetSpeedOrder, PillDoubleClickAction,
    PillSurface, PriorityClass, RuleAction, TASKBAR_SUPPORTED_METRICS, TaskbarLayoutMode,
    TrayIconStyle, WidgetDensity, WidgetMetric,
};
use velt_state::AppState;

#[cfg(test)]
#[test]
fn isolated_network_preview_uses_readiness_not_placeholders() -> windows_core::Result<()> {
    use velt_core::{SampleStatus, SystemSnapshot, SystemSummary};
    let ui = VeltUi::new(96)?;
    let mut state = AppState::new();
    for (i, status) in [
        SampleStatus::NotRequested,
        SampleStatus::Unavailable,
        SampleStatus::Ready,
    ]
    .into_iter()
    .enumerate()
    {
        state.apply_snapshot(std::sync::Arc::new(SystemSnapshot {
            timestamp_ms: (i as u64 + 1) * 1000,
            summary: SystemSummary {
                network_status: status,
                cpu_pending: i < 2,
                net_tx_bytes_per_sec: 4096,
                ..Default::default()
            },
            processes: vec![],
            ports: vec![],
        }));
        let metrics = ui.live_preview_pill_metrics(&state);
        assert_eq!(metrics.cpu_pct, (i == 2).then_some(0.0));
        assert_eq!(metrics.rx_bps, (status == SampleStatus::Ready).then_some(0));
        assert_eq!(
            metrics.tx_bps,
            (status == SampleStatus::Ready).then_some(4096)
        );
    }
    Ok(())
}

pub(crate) const fn net_speed_order_badge(order: NetSpeedOrder) -> &'static str {
    match order {
        NetSpeedOrder::UploadTop => "↑ / ↓",
        NetSpeedOrder::DownloadTop => "↓ / ↑",
    }
}

pub(crate) const SETTINGS_CATEGORY_COUNT: usize = 6;

pub(crate) fn settings_categories() -> [&'static str; SETTINGS_CATEGORY_COUNT] {
    let s = &velt_core::i18n::strings().ui_settings;
    [
        s.cat_appearance,
        s.cat_floating_pill,
        s.cat_taskbar_tray,
        s.cat_monitoring,
        s.cat_hotkeys,
        s.cat_system,
    ]
}

fn settings_category_subtitles() -> [&'static str; SETTINGS_CATEGORY_COUNT] {
    let s = &velt_core::i18n::strings().ui_settings;
    [
        s.sub_appearance,
        s.sub_floating_pill,
        s.sub_taskbar_tray,
        s.sub_monitoring,
        s.sub_hotkeys,
        s.sub_system,
    ]
}

pub(crate) fn elevate_label() -> &'static str {
    velt_core::i18n::strings().ui_settings.elevate_label
}
const SIDEBAR_W: f32 = 196.0;
const GROUP_GAP: f32 = 22.0;
const CARD_RADIUS: f32 = 10.0;
const ROW_PAD_X: f32 = 16.0;

const fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

impl VeltUi {
    #[inline(never)]
    pub(crate) fn draw_settings_tab(&mut self, r: Rect, state: &AppState) {
        let t = self.theme;
        let ss = &velt_core::i18n::strings().ui_settings;
        let active = self.settings_category.min(SETTINGS_CATEGORY_COUNT - 1);
        let wide = r.w >= 720.0;

        let content_area = if wide {
            let side = Rect::new(r.x, r.y, SIDEBAR_W, r.h);
            self.draw_settings_sidebar(side, active);
            Rect::new(r.x + SIDEBAR_W, r.y, (r.w - SIDEBAR_W).max(1.0), r.h)
        } else {
            let strip_h = 74.0;
            let strip = Rect::new(r.x, r.y, r.w, strip_h);
            self.draw_settings_compact_nav(strip, active);
            Rect::new(r.x, r.y + strip_h, r.w, (r.h - strip_h).max(1.0))
        };

        self.painter.fill_rect(content_area, &t.surface);
        // Keep recovery actions outside the scrolling viewport and its hit clipping.
        let content_area = if let Some(msg) = self.settings_warning {
            let narrow = content_area.w < 410.0;
            let height = if narrow { 66.0 } else { 42.0 };
            let left = content_area.x + 10.0;
            let y = content_area.y;
            let button_x = if narrow {
                left
            } else {
                content_area.x + content_area.w - 166.0
            };
            let button_y = y + if narrow { 30.0 } else { 6.0 };
            self.painter.draw_text(
                msg,
                Rect::new(
                    left,
                    y,
                    if narrow {
                        content_area.w - 20.0
                    } else {
                        button_x - left - 4.0
                    },
                    if narrow { 30.0 } else { height },
                ),
                FontStyle::Small,
                TextAlign::Left,
                &t.danger,
            );
            self.draw_system_icon_btn(
                Rect::new(button_x, button_y, 74.0, 30.0),
                ss.btn_retry,
                2,
                false,
                UiAction::RetrySettingsSave,
            );
            self.draw_system_icon_btn(
                Rect::new(button_x + 82.0, button_y, 74.0, 30.0),
                ss.btn_export,
                0,
                false,
                UiAction::ExportSettingsJson,
            );
            Rect::new(
                content_area.x,
                y + height,
                content_area.w,
                (content_area.h - height).max(1.0),
            )
        } else {
            content_area
        };
        let pw = (content_area.w - 48.0).clamp(260.0, 820.0);
        let px = (content_area.x + (content_area.w - pw) * 0.5).floor();
        let searching = !self.settings_search.trim().is_empty();

        // Full right pane is scrollable so the page title scrolls cleanly with content.
        let viewport = Rect::new(
            content_area.x,
            content_area.y,
            content_area.w,
            content_area.h.max(1.0),
        );
        self.list_scroll.viewport = viewport;
        let hit_start = self.hit_regions.len();
        let dbl_start = self.dbl_regions.len();
        let rclick_start = self.rclick_regions.len();
        let input_start = self.text_input_rects.len();
        let reveal_rules = std::mem::take(&mut self.settings_reveal_rules) && active == 3;
        let clip = self.painter.push_clip(viewport);

        for pass in 0..2 {
            self.permission_status_rect = None;
            self.metric_order_card = None;
            #[cfg(test)]
            self.settings_row_bounds.borrow_mut().clear();
            let offset = self.list_scroll.offset;
            let mut page = Rect::new(px, viewport.y + 18.0 - offset, pw, 0.0);
            self.painter.fill_rect(viewport, &t.surface);

            // Scrollable page header (title + subtitle + divider)
            if searching {
                let mut buf = std::mem::take(&mut self.label_buf);
                buf.clear();
                let _ = write!(
                    &mut buf,
                    "{}{}\"",
                    ss.search_results_prefix,
                    self.settings_search.trim()
                );
                self.painter.draw_text(
                    &buf,
                    Rect::new(page.x, page.y, page.w, 26.0),
                    FontStyle::Brand,
                    TextAlign::Left,
                    &t.text_1,
                );
                self.label_buf = buf;
                self.painter.draw_text(
                    ss.search_results_sub,
                    Rect::new(page.x, page.y + 28.0, page.w, 18.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
            } else {
                let categories = settings_categories();
                let subtitles = settings_category_subtitles();
                self.painter.draw_text(
                    categories[active],
                    Rect::new(page.x, page.y, page.w, 26.0),
                    FontStyle::Brand,
                    TextAlign::Left,
                    &t.text_1,
                );
                self.painter.draw_text(
                    subtitles[active],
                    Rect::new(page.x, page.y + 28.0, page.w, 18.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_3,
                );
            }
            let div_y = page.y + 56.0;
            self.painter
                .draw_line(px, div_y + 0.5, px + pw, div_y + 0.5, 1.0, &t.border);
            page.y = div_y + 18.0;

            if searching {
                self.draw_settings_search_results(&mut page, state);
            } else {
                match active {
                    0 => self.draw_appearance_page(&mut page),
                    1 => self.draw_floating_pill_page(&mut page, state),
                    2 => self.draw_taskbar_tray_page(&mut page, state),
                    3 => self.draw_monitoring_page(&mut page),
                    4 => self.draw_hotkeys_interaction_page(&mut page),
                    _ => self.draw_system_config_page(&mut page, state),
                }
            }

            self.list_scroll.content_h = page.y + 28.0 - (viewport.y - offset);
            if reveal_rules
                && pass == 0
                && let Some(input) = self.hit_regions[hit_start..]
                    .iter()
                    .find(|hit| hit.action == UiAction::FocusRuleInput)
            {
                self.list_scroll.offset = (offset + input.rect.y - viewport.y - 28.0)
                    .clamp(0.0, self.list_scroll.max_scroll());
                self.list_scroll.target = self.list_scroll.offset;
            }
            self.clamp_list_scroll(viewport.h, self.list_scroll.content_h);
            if pass == 1 || (self.list_scroll.offset - offset).abs() < 0.5 {
                break;
            }
            self.hit_regions.truncate(hit_start);
            self.dbl_regions.truncate(dbl_start);
            self.rclick_regions.truncate(rclick_start);
            self.text_input_rects.truncate(input_start);
        }

        drop(clip);
        self.clip_regions_since(hit_start, dbl_start, rclick_start, viewport);
        if self
            .permission_focus
            .as_ref()
            .is_some_and(|a| !self.permission_available(a))
        {
            self.clear_permission_focus();
        }
    }

    fn draw_settings_sidebar(&mut self, side: Rect, active: usize) {
        let t = self.theme;
        let bg = if t.mode == ThemeMode::Dark {
            t.sidebar
        } else {
            rgb(0xFA, 0xFB, 0xFC)
        };
        self.painter.fill_rect(side, &bg);
        self.painter.draw_line(
            side.x + side.w - 0.5,
            side.y,
            side.x + side.w - 0.5,
            side.y + side.h,
            1.0,
            &t.border,
        );

        let ss = &velt_core::i18n::strings().ui_settings;
        // Search box at top of left sidebar
        let search_r = Rect::new(side.x + 12.0, side.y + 14.0, side.w - 24.0, 30.0);
        let search_focused = self.is_input_focused(FocusedInput::SettingsSearch);
        let query = std::mem::take(&mut self.settings_search);
        self.draw_text_input(TextInputSpec {
            rect: search_r,
            text: &query,
            placeholder: ss.search_placeholder,
            font: FontStyle::Small,
            radius: 7.0,
            bg: t.panel,
            border: if search_focused { t.ink } else { t.border },
            pad_left: 26.0,
            pad_right: if query.is_empty() { 10.0 } else { 24.0 },
            focused: search_focused,
            alpha: 1.0,
            focus_action: Some(UiAction::FocusSettingsSearch),
            clear_action: (!query.is_empty()).then_some((
                UiAction::ClearSettingsSearch,
                widgets::CloseBtnStyle::Ghost,
                true,
            )),
        });
        // Draw small magnifying glass icon inside search box
        let cx = search_r.x + 12.5;
        let cy = search_r.y + search_r.h * 0.5 - 0.5;
        self.painter.stroke_circle(cx, cy, 4.0, 1.2, &t.text_3);
        self.painter
            .draw_line(cx + 2.8, cy + 2.8, cx + 5.5, cy + 5.5, 1.2, &t.text_3);
        self.settings_search = query;

        // 6 navigation items
        let mut ny = search_r.y + search_r.h + 14.0;
        let searching = !self.settings_search.trim().is_empty();
        for (idx, label) in settings_categories().iter().enumerate() {
            let item_r = Rect::new(side.x + 10.0, ny, side.w - 20.0, 34.0);
            let is_active = !searching && idx == active;
            let hovered =
                !self.any_overlay_open() && item_r.contains(self.hover_pos.0, self.hover_pos.1);

            if is_active {
                let active_bg = if t.mode == ThemeMode::Dark {
                    t.nav_active
                } else {
                    rgb(0xEF, 0xF1, 0xF4)
                };
                self.painter.fill_rounded_rect(item_r, 8.0, &active_bg);
                self.painter
                    .stroke_rounded_rect(item_r, 8.0, 1.0, &t.border);
            } else if hovered {
                self.painter.fill_rounded_rect(item_r, 8.0, &t.hover);
            }

            let icon_color = if is_active { t.text_1 } else { t.text_2 };
            let icon_r = Rect::new(item_r.x + 10.0, item_r.y + 9.0, 16.0, 16.0);
            self.draw_settings_nav_icon(idx, icon_r, &icon_color);

            let badge_w = if idx == 1 && self.floating_pill_enabled {
                34.0
            } else {
                0.0
            };
            self.painter.draw_text(
                label,
                Rect::new(
                    item_r.x + 32.0,
                    item_r.y,
                    item_r.w - 38.0 - badge_w,
                    item_r.h,
                ),
                if is_active {
                    FontStyle::BodyMedium
                } else {
                    FontStyle::Body
                },
                TextAlign::Left,
                if is_active { &t.text_1 } else { &t.text_2 },
            );

            if idx == 1 && self.floating_pill_enabled {
                let badge = Rect::new(item_r.x + item_r.w - 36.0, item_r.y + 8.0, 28.0, 18.0);
                self.painter.fill_rounded_rect(badge, 4.0, &t.panel);
                self.painter.stroke_rounded_rect(badge, 4.0, 1.0, &t.border);
                self.painter.draw_text(
                    ss.badge_on,
                    badge,
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_2,
                );
            }

            self.push_hit(item_r, UiAction::JumpSettingsSection(idx));
            ny += 38.0;
        }
    }

    fn draw_settings_compact_nav(&mut self, strip: Rect, active: usize) {
        let t = self.theme;
        let ss = &velt_core::i18n::strings().ui_settings;
        self.painter.fill_rect(strip, &t.surface);
        let search_r = Rect::new(strip.x + 12.0, strip.y + 6.0, strip.w - 24.0, 26.0);
        let search_focused = self.is_input_focused(FocusedInput::SettingsSearch);
        let query = std::mem::take(&mut self.settings_search);
        self.draw_text_input(TextInputSpec {
            rect: search_r,
            text: &query,
            placeholder: ss.search_placeholder,
            font: FontStyle::Small,
            radius: 6.0,
            bg: t.panel,
            border: if search_focused { t.ink } else { t.border },
            pad_left: 10.0,
            pad_right: if query.is_empty() { 10.0 } else { 22.0 },
            focused: search_focused,
            alpha: 1.0,
            focus_action: Some(UiAction::FocusSettingsSearch),
            clear_action: (!query.is_empty()).then_some((
                UiAction::ClearSettingsSearch,
                widgets::CloseBtnStyle::Ghost,
                true,
            )),
        });
        self.settings_search = query;

        let tab_y = strip.y + 38.0;
        let gap = 4.0;
        let avail_w = (strip.w - 24.0 - gap * 5.0).max(60.0);
        let tab_w = (avail_w / 6.0).floor();
        let short_labels = [
            ss.cat_short_appearance,
            ss.cat_short_pill,
            ss.cat_short_taskbar,
            ss.cat_short_monitoring,
            ss.cat_short_hotkeys,
            ss.cat_short_system,
        ];
        for (idx, label) in short_labels.iter().enumerate() {
            let tr = Rect::new(
                strip.x + 12.0 + idx as f32 * (tab_w + gap),
                tab_y,
                tab_w,
                28.0,
            );
            let is_active = idx == active;
            if is_active {
                self.painter.fill_rounded_rect(tr, 6.0, &t.nav_active);
                self.painter.stroke_rounded_rect(tr, 6.0, 1.0, &t.border);
            }
            self.painter.draw_text(
                label,
                tr,
                FontStyle::Small,
                TextAlign::Center,
                if is_active { &t.text_1 } else { &t.text_2 },
            );
            self.push_hit(tr, UiAction::JumpSettingsSection(idx));
        }
        self.painter.draw_line(
            strip.x,
            strip.y + strip.h - 0.5,
            strip.x + strip.w,
            strip.y + strip.h - 0.5,
            1.0,
            &t.border,
        );
    }

    fn draw_settings_nav_icon(&self, idx: usize, r: Rect, color: &D2D1_COLOR_F) {
        let cx = r.x + r.w * 0.5;
        let cy = r.y + r.h * 0.5;
        match idx {
            0 => {
                // Palette icon
                self.painter.stroke_circle(cx, cy, 5.8, 1.25, color);
                self.painter.fill_circle(cx - 2.0, cy - 1.5, 1.1, color);
                self.painter.fill_circle(cx + 1.5, cy - 2.0, 1.1, color);
                self.painter.fill_circle(cx - 1.5, cy + 2.0, 1.1, color);
            }
            1 => {
                // Layers / floating window icon
                self.painter.stroke_rounded_rect(
                    Rect::new(r.x + 2.0, r.y + 3.0, 12.0, 7.0),
                    2.0,
                    1.2,
                    color,
                );
                self.painter
                    .draw_line(r.x + 4.0, r.y + 12.5, r.x + 12.0, r.y + 12.5, 1.2, color);
            }
            2 => {
                // Taskbar & dock icon
                self.painter.stroke_rounded_rect(
                    Rect::new(r.x + 2.0, r.y + 2.5, 12.0, 11.0),
                    2.0,
                    1.2,
                    color,
                );
                self.painter
                    .draw_line(r.x + 2.5, r.y + 10.0, r.x + 13.5, r.y + 10.0, 1.1, color);
            }
            3 => {
                // Shield / monitoring icon
                self.painter
                    .draw_line(cx, r.y + 2.0, r.x + 13.0, r.y + 4.5, 1.2, color);
                self.painter
                    .draw_line(r.x + 13.0, r.y + 4.5, r.x + 12.0, r.y + 10.5, 1.2, color);
                self.painter
                    .draw_line(r.x + 12.0, r.y + 10.5, cx, r.y + 14.0, 1.2, color);
                self.painter
                    .draw_line(cx, r.y + 14.0, r.x + 4.0, r.y + 10.5, 1.2, color);
                self.painter
                    .draw_line(r.x + 4.0, r.y + 10.5, r.x + 3.0, r.y + 4.5, 1.2, color);
                self.painter
                    .draw_line(r.x + 3.0, r.y + 4.5, cx, r.y + 2.0, 1.2, color);
            }
            4 => {
                // Keyboard / hotkeys icon
                self.painter.stroke_rounded_rect(
                    Rect::new(r.x + 1.5, r.y + 4.0, 13.0, 8.5),
                    2.0,
                    1.2,
                    color,
                );
                self.painter
                    .draw_line(r.x + 4.0, r.y + 7.0, r.x + 6.0, r.y + 7.0, 1.2, color);
                self.painter
                    .draw_line(r.x + 7.5, r.y + 7.0, r.x + 9.5, r.y + 7.0, 1.2, color);
                self.painter
                    .draw_line(r.x + 5.0, r.y + 10.0, r.x + 11.0, r.y + 10.0, 1.2, color);
            }
            _ => {
                // Sliders / system config icon
                self.painter
                    .draw_line(r.x + 2.5, r.y + 4.5, r.x + 13.5, r.y + 4.5, 1.2, color);
                self.painter
                    .draw_line(r.x + 2.5, r.y + 8.5, r.x + 13.5, r.y + 8.5, 1.2, color);
                self.painter
                    .draw_line(r.x + 2.5, r.y + 12.5, r.x + 13.5, r.y + 12.5, 1.2, color);
                self.painter.fill_circle(r.x + 6.0, r.y + 4.5, 1.6, color);
                self.painter.fill_circle(r.x + 10.5, r.y + 8.5, 1.6, color);
                self.painter.fill_circle(r.x + 5.5, r.y + 12.5, 1.6, color);
            }
        }
    }

    fn draw_group_header(&self, page: &mut Rect, title: &str, right_hint: Option<&str>) {
        let t = self.theme;
        let h = 22.0;
        if let Some(hint) = right_hint {
            let split = (page.w * 0.48).min(280.0);
            self.painter.draw_text(
                title,
                Rect::new(page.x, page.y, split, h),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            if page.w >= 420.0 {
                self.painter.draw_text(
                    hint,
                    Rect::new(page.x + split, page.y, page.w - split, h),
                    FontStyle::Small,
                    TextAlign::Right,
                    &t.text_3,
                );
            }
        } else {
            self.painter.draw_text(
                title,
                Rect::new(page.x, page.y, page.w, h),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
        }
        page.y += 28.0;
    }

    fn draw_grouped_card_shell(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        let t = self.theme;
        let card = Rect::new(x, y, w, h);
        self.painter.fill_rounded_rect(card, CARD_RADIUS, &t.panel);
        self.painter
            .stroke_rounded_rect(card, CARD_RADIUS, 1.0, &t.border);
        #[cfg(test)]
        self.settings_row_bounds.borrow_mut().push(card);
        card
    }

    fn grouped_row_height(card_w: f32, control_w: f32) -> f32 {
        if card_w < control_w + 180.0 {
            92.0
        } else {
            62.0
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_grouped_row(
        &self,
        card_x: f32,
        row_y: f32,
        card_w: f32,
        row_h: f32,
        divider: bool,
        title: &str,
        desc: &str,
        control_size: (f32, f32),
    ) -> Rect {
        let t = self.theme;
        if divider {
            self.painter.draw_line(
                card_x + ROW_PAD_X,
                row_y + 0.5,
                card_x + card_w - ROW_PAD_X,
                row_y + 0.5,
                1.0,
                &t.border,
            );
        }
        let stacked = card_w < control_size.0 + 180.0;
        let text_w = if stacked {
            (card_w - ROW_PAD_X * 2.0).max(40.0)
        } else {
            (card_w - ROW_PAD_X * 2.0 - control_size.0 - 16.0).max(40.0)
        };
        let title_y = if stacked { row_y + 10.0 } else { row_y + 12.0 };
        self.painter.draw_text(
            title,
            Rect::new(card_x + ROW_PAD_X, title_y, text_w, 20.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        self.painter.draw_text(
            desc,
            Rect::new(card_x + ROW_PAD_X, title_y + 20.0, text_w, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_3,
        );
        if stacked {
            let cw = control_size.0.min((card_w - ROW_PAD_X * 2.0).max(32.0));
            Rect::new(
                card_x + ROW_PAD_X,
                row_y + row_h - control_size.1 - 10.0,
                cw,
                control_size.1,
            )
        } else {
            Rect::new(
                card_x + card_w - ROW_PAD_X - control_size.0,
                row_y + (row_h - control_size.1) * 0.5,
                control_size.0,
                control_size.1,
            )
        }
    }

    fn draw_segmented_control(&mut self, r: Rect, items: &[(&str, bool, UiAction)]) {
        if items.is_empty() {
            return;
        }
        let t = self.theme;
        let track_bg = if t.mode == ThemeMode::Dark {
            t.sidebar
        } else {
            rgb(0xF1, 0xF3, 0xF5)
        };
        self.painter.fill_rounded_rect(r, 7.0, &track_bg);
        self.painter.stroke_rounded_rect(r, 7.0, 1.0, &t.border);

        let pad = 2.5;
        let gap = 2.0;
        let n = items.len() as f32;
        let item_w = ((r.w - pad * 2.0 - gap * (n - 1.0)) / n).max(20.0);
        let item_h = (r.h - pad * 2.0).max(16.0);

        for (i, (label, selected, action)) in items.iter().enumerate() {
            let ir = Rect::new(
                r.x + pad + i as f32 * (item_w + gap),
                r.y + pad,
                item_w,
                item_h,
            );
            let hovered =
                !self.any_overlay_open() && ir.contains(self.hover_pos.0, self.hover_pos.1);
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
            if self.permission_focus.as_ref() == Some(action) && !self.any_overlay_open() {
                self.painter.stroke_rounded_rect(ir, 5.5, 2.0, &t.focus);
            }
        }
    }

    fn draw_checkmark(&self, cx: f32, cy: f32, color: &D2D1_COLOR_F) {
        self.painter
            .draw_line(cx - 4.0, cy, cx - 1.0, cy + 3.0, 1.6, color);
        self.painter
            .draw_line(cx - 1.0, cy + 3.0, cx + 4.5, cy - 3.0, 1.6, color);
    }

    fn draw_trash_icon(&self, r: Rect, color: &D2D1_COLOR_F) {
        let cx = r.x + r.w * 0.5;
        let cy = r.y + r.h * 0.5;
        self.painter
            .draw_line(cx - 5.0, cy - 4.0, cx + 5.0, cy - 4.0, 1.2, color);
        self.painter
            .draw_line(cx - 2.0, cy - 6.0, cx + 2.0, cy - 6.0, 1.2, color);
        self.painter
            .stroke_rounded_rect(Rect::new(cx - 4.0, cy - 4.0, 8.0, 9.5), 1.5, 1.2, color);
        self.painter
            .draw_line(cx - 1.5, cy - 1.5, cx - 1.5, cy + 3.0, 1.0, color);
        self.painter
            .draw_line(cx + 1.5, cy - 1.5, cx + 1.5, cy + 3.0, 1.0, color);
    }

    fn search_matches(&self, keywords: &str) -> bool {
        let q = self.settings_search.trim();
        if q.is_empty() {
            return true;
        }
        keywords.to_lowercase().contains(&q.to_lowercase())
    }

    fn draw_settings_search_results(&mut self, page: &mut Rect, state: &AppState) {
        let mut any = false;
        if self.search_matches(
            "语言 界面语言 简体中文 中文 english language locale i18n 跟随系统 follow system",
        ) {
            self.draw_appearance_language_group(page);
            any = true;
        }
        if self
            .search_matches("主题 浅色 深色 暗色 跟随系统 陶瓷 深碳 外观 theme light dark system")
        {
            self.draw_appearance_theme_group(page);
            any = true;
        }
        if self.search_matches(
            "强调色 配色 主题色 纯黑白 多色 电光蓝 翡翠绿 博朗朱橙 极光紫 自定义 hex accent color",
        ) {
            self.draw_appearance_accent_group(page);
            any = true;
        }
        if self.search_matches(
            "缩放 字号 字体 密度 行高 紧凑 标准 宽松 单位 字节 kb kib gb font density unit",
        ) {
            self.draw_appearance_typography_group(page);
            any = true;
        }
        if self.search_matches("桌面浮窗 悬浮窗 预览 灵动胶囊 精工面板 极简微条 环形仪表 材质 不透明度 透明度 指标 排序 顺序 上传 下载 网速 密度 紧凑 标准 宽松 标签 进度条 双击 锁定 磁吸 穿透 pill float overlay opacity net speed upload download order density compact standard comfortable labels") {
            self.draw_floating_pill_page(page, state);
            any = true;
        }
        if self.search_matches(
            "任务栏 状态栏 停靠 对齐 靠左 居中 靠右 托盘 动态图标 走势 占比柱 数字 上传 下载 网速 排序 顺序 指标 taskbar tray net speed upload download order metric",
        ) {
            self.draw_taskbar_tray_page(page, state);
            any = true;
        }
        if self.search_matches("监控 自动化 场景 平衡办公 开发者 游戏免打扰 采样 刷新 频率 processor utility 异常检测 告警 阈值 全屏 避让 看门狗 规则 watchdog") {
            self.draw_monitoring_page(page);
            any = true;
        }
        if self.search_matches("快捷键 热键 录制 清理内存 探测器 默认启动视图 关闭按钮 托盘 置顶 悬停 冻结排序 hotkey shortcut") {
            self.draw_hotkeys_interaction_page(page);
            any = true;
        }
        if self.search_matches("系统与配置 运行权限 默认运行权限 普通用户 管理员 以管理员身份重启 Velt 提权 elevate uac 开机自启动策略 ifeo 默认任务管理器 硬件加速 direct2d 导出 导入 json 恢复默认 更新 版本 关于 autostart update 初始化引导 引导 向导 onboarding setup guide wizard") {
            self.draw_system_config_page(page, state);
            any = true;
        }
        if !any {
            let empty_r = Rect::new(page.x, page.y + 24.0, page.w, 80.0);
            widgets::draw_empty_state(
                &self.painter,
                &self.theme,
                empty_r,
                velt_core::i18n::strings().ui_settings.search_empty,
                None,
                None,
            );
            page.y += 120.0;
        }
    }

    // =========================================================================
    // Page 0: 外观与排版 (Screenshot 1 + Follow System)
    // =========================================================================

    fn draw_appearance_page(&mut self, page: &mut Rect) {
        self.draw_appearance_language_group(page);
        self.draw_appearance_theme_group(page);
        self.draw_appearance_accent_group(page);
        self.draw_appearance_typography_group(page);
    }

    fn draw_appearance_language_group(&mut self, page: &mut Rect) {
        use velt_core::i18n::{Language, SUPPORTED_LANGUAGES};
        let s = velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, s.group_language, None);
        const MAX_LANG_OPTIONS: usize = 8;
        let mut opts: [(&str, bool, UiAction); MAX_LANG_OPTIONS] =
            std::array::from_fn(|_| ("", false, UiAction::SetLanguage(Language::Auto)));
        opts[0] = (
            s.lang_follow_system,
            self.language == Language::Auto,
            UiAction::SetLanguage(Language::Auto),
        );
        let mut count = 1usize;
        for meta in SUPPORTED_LANGUAGES {
            if count < MAX_LANG_OPTIONS {
                opts[count] = (
                    meta.native_name,
                    self.language == meta.lang,
                    UiAction::SetLanguage(meta.lang),
                );
                count += 1;
            }
        }
        let ctrl_w = ((count as f32) * 96.0).min((page.w - 32.0).max(174.0));
        let h = Self::grouped_row_height(page.w, ctrl_w);
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, h);
        let c = self.draw_grouped_row(
            card.x,
            card.y,
            card.w,
            h,
            false,
            s.row_language_title,
            s.row_language_desc,
            (ctrl_w, 30.0),
        );
        self.draw_segmented_control(c, &opts[..count]);
        page.y += h + GROUP_GAP;
    }

    fn draw_appearance_theme_group(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_theme, None);
        let t = self.theme;
        let cols = if page.w >= 540.0 { 3 } else { 1 };
        let gap = 12.0;
        let card_w = if cols == 3 {
            ((page.w - gap * 2.0) / 3.0).floor()
        } else {
            page.w
        };
        let card_h = 136.0;
        let cards = [
            (
                ss.theme_light_title,
                ss.theme_light_desc,
                !self.theme_follow_system && t.mode == ThemeMode::Light,
                UiAction::SetThemeDark(false),
                0u8,
            ),
            (
                ss.theme_dark_title,
                ss.theme_dark_desc,
                !self.theme_follow_system && t.mode == ThemeMode::Dark,
                UiAction::SetThemeDark(true),
                1u8,
            ),
            (
                ss.theme_system_title,
                ss.theme_system_desc,
                self.theme_follow_system,
                UiAction::SetThemeFollowSystem,
                2u8,
            ),
        ];

        for (i, (title, desc, selected, action, kind)) in cards.iter().enumerate() {
            let cx = if cols == 3 {
                page.x + i as f32 * (card_w + gap)
            } else {
                page.x
            };
            let cy = if cols == 3 {
                page.y
            } else {
                page.y + i as f32 * (card_h + 10.0)
            };
            let cr = Rect::new(cx, cy, card_w, card_h);
            let hovered =
                !self.any_overlay_open() && cr.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.fill_rounded_rect(cr, CARD_RADIUS, &t.panel);
            let border = if *selected {
                t.ink
            } else if hovered {
                t.border_strong
            } else {
                t.border
            };
            self.painter.stroke_rounded_rect(
                cr,
                CARD_RADIUS,
                if *selected { 1.6 } else { 1.0 },
                &border,
            );
            #[cfg(test)]
            self.settings_row_bounds.borrow_mut().push(cr);

            // Mini wireframe preview box
            let pre = Rect::new(cr.x + 10.0, cr.y + 10.0, cr.w - 20.0, 72.0);
            self.draw_theme_mini_preview(pre, *kind);

            // Bottom title + description + selected checkmark
            self.painter.draw_text(
                title,
                Rect::new(cr.x + 12.0, cr.y + 90.0, cr.w - 40.0, 20.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                desc,
                Rect::new(cr.x + 12.0, cr.y + 110.0, cr.w - 24.0, 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            if *selected {
                let badge_cx = cr.x + cr.w - 20.0;
                let badge_cy = cr.y + 100.0;
                self.painter.fill_circle(badge_cx, badge_cy, 8.0, &t.ink);
                self.draw_checkmark(badge_cx, badge_cy, &t.panel);
            }
            self.push_hit(cr, action.clone());
        }
        page.y += if cols == 3 {
            card_h + GROUP_GAP
        } else {
            3.0 * card_h + 20.0 + GROUP_GAP
        };
    }

    fn draw_theme_mini_preview(&self, pre: Rect, kind: u8) {
        let light_bg = rgb(0xF6, 0xF7, 0xF9);
        let light_panel = rgb(0xFF, 0xFF, 0xFF);
        let light_line = rgb(0xE2, 0xE5, 0xEB);
        let light_bar = rgb(0xD0, 0xD5, 0xDD);
        let dark_bg = rgb(0x14, 0x15, 0x19);
        let dark_panel = rgb(0x1E, 0x20, 0x26);
        let dark_line = rgb(0x2E, 0x31, 0x3A);
        let dark_bar = rgb(0x3F, 0x44, 0x51);
        let accent = self.theme.accent;

        match kind {
            0 => {
                // Light wireframe
                self.painter.fill_rounded_rect(pre, 6.0, &light_bg);
                self.painter.stroke_rounded_rect(pre, 6.0, 1.0, &light_line);
                self.painter.fill_rounded_rect(
                    Rect::new(pre.x + 6.0, pre.y + 8.0, 22.0, pre.h - 16.0),
                    3.0,
                    &light_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(pre.x + 34.0, pre.y + 8.0, pre.w - 42.0, 22.0),
                    3.0,
                    &light_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(pre.x + 34.0, pre.y + 36.0, pre.w - 42.0, 28.0),
                    3.0,
                    &light_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        pre.x + 40.0,
                        pre.y + 15.0,
                        (pre.w - 64.0).max(16.0) * 0.55,
                        5.0,
                    ),
                    2.5,
                    &accent,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        pre.x + 40.0,
                        pre.y + 44.0,
                        (pre.w - 64.0).max(16.0) * 0.75,
                        4.0,
                    ),
                    2.0,
                    &light_bar,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        pre.x + 40.0,
                        pre.y + 52.0,
                        (pre.w - 64.0).max(16.0) * 0.45,
                        4.0,
                    ),
                    2.0,
                    &light_bar,
                );
            }
            1 => {
                // Dark wireframe
                self.painter.fill_rounded_rect(pre, 6.0, &dark_bg);
                self.painter.stroke_rounded_rect(pre, 6.0, 1.0, &dark_line);
                self.painter.fill_rounded_rect(
                    Rect::new(pre.x + 6.0, pre.y + 8.0, 22.0, pre.h - 16.0),
                    3.0,
                    &dark_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(pre.x + 34.0, pre.y + 8.0, pre.w - 42.0, 22.0),
                    3.0,
                    &dark_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(pre.x + 34.0, pre.y + 36.0, pre.w - 42.0, 28.0),
                    3.0,
                    &dark_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        pre.x + 40.0,
                        pre.y + 15.0,
                        (pre.w - 64.0).max(16.0) * 0.55,
                        5.0,
                    ),
                    2.5,
                    &accent,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        pre.x + 40.0,
                        pre.y + 44.0,
                        (pre.w - 64.0).max(16.0) * 0.75,
                        4.0,
                    ),
                    2.0,
                    &dark_bar,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        pre.x + 40.0,
                        pre.y + 52.0,
                        (pre.w - 64.0).max(16.0) * 0.45,
                        4.0,
                    ),
                    2.0,
                    &dark_bar,
                );
            }
            _ => {
                // Split light + dark wireframe for Follow System
                let half = (pre.w * 0.5).floor();
                let left_r = Rect::new(pre.x, pre.y, half, pre.h);
                let right_r = Rect::new(pre.x + half, pre.y, pre.w - half, pre.h);
                self.painter.fill_rounded_rect(pre, 6.0, &light_bg);
                self.painter.fill_rect(right_r, &dark_bg);
                // Left mini blocks
                self.painter.fill_rounded_rect(
                    Rect::new(
                        left_r.x + 8.0,
                        left_r.y + 10.0,
                        (half - 16.0).max(12.0),
                        22.0,
                    ),
                    3.0,
                    &light_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        left_r.x + 8.0,
                        left_r.y + 38.0,
                        (half - 16.0).max(12.0),
                        24.0,
                    ),
                    3.0,
                    &light_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        left_r.x + 14.0,
                        left_r.y + 18.0,
                        (half - 28.0).max(10.0) * 0.7,
                        4.5,
                    ),
                    2.0,
                    &accent,
                );
                // Right mini blocks
                self.painter.fill_rounded_rect(
                    Rect::new(
                        right_r.x + 8.0,
                        right_r.y + 10.0,
                        (right_r.w - 16.0).max(12.0),
                        22.0,
                    ),
                    3.0,
                    &dark_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        right_r.x + 8.0,
                        right_r.y + 38.0,
                        (right_r.w - 16.0).max(12.0),
                        24.0,
                    ),
                    3.0,
                    &dark_panel,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        right_r.x + 14.0,
                        right_r.y + 18.0,
                        (right_r.w - 28.0).max(10.0) * 0.7,
                        4.5,
                    ),
                    2.0,
                    &accent,
                );
                self.painter.draw_line(
                    pre.x + half,
                    pre.y + 1.0,
                    pre.x + half,
                    pre.y + pre.h - 1.0,
                    1.0,
                    &self.theme.border,
                );
                self.painter
                    .stroke_rounded_rect(pre, 6.0, 1.0, &self.theme.border);
            }
        }
    }

    fn draw_appearance_accent_group(&mut self, page: &mut Rect) {
        let i18n = velt_core::i18n::strings();
        let ss = &i18n.ui_settings;
        let st = &i18n.ui_theme;
        self.draw_group_header(page, ss.group_accent, Some(ss.group_accent_hint));
        let t = self.theme;
        let mut custom_buf = std::mem::take(&mut self.label_buf);
        custom_buf.clear();
        if let Some(hex) = self.custom_accent_hex {
            let _ = write!(&mut custom_buf, "{}{hex:06X}", ss.accent_custom_prefix);
        } else {
            custom_buf.push_str(ss.accent_custom_default);
        }

        let pill_specs: [(&str, AccentColor, D2D1_COLOR_F, f32); 7] = [
            (
                st.accent_mono,
                AccentColor::Mono,
                t.ink,
                (self
                    .painter
                    .measure_text_width(st.accent_mono, FontStyle::Small)
                    .ceil()
                    + 36.0)
                    .max(74.0),
            ),
            (
                ss.accent_multi_label,
                AccentColor::Multi,
                rgb(0x25, 0x63, 0xEB),
                (self
                    .painter
                    .measure_text_width(ss.accent_multi_label, FontStyle::Small)
                    .ceil()
                    + 38.0)
                    .max(96.0),
            ),
            (
                st.accent_cobalt,
                AccentColor::Cobalt,
                rgb(0x25, 0x63, 0xEB),
                (self
                    .painter
                    .measure_text_width(st.accent_cobalt, FontStyle::Small)
                    .ceil()
                    + 36.0)
                    .max(78.0),
            ),
            (
                st.accent_emerald,
                AccentColor::Emerald,
                rgb(0x05, 0x96, 0x69),
                (self
                    .painter
                    .measure_text_width(st.accent_emerald, FontStyle::Small)
                    .ceil()
                    + 36.0)
                    .max(82.0),
            ),
            (
                st.accent_orange,
                AccentColor::Orange,
                rgb(0xEA, 0x58, 0x0C),
                (self
                    .painter
                    .measure_text_width(st.accent_orange, FontStyle::Small)
                    .ceil()
                    + 36.0)
                    .max(92.0),
            ),
            (
                st.accent_violet,
                AccentColor::Violet,
                rgb(0x7C, 0x3A, 0xED),
                (self
                    .painter
                    .measure_text_width(st.accent_violet, FontStyle::Small)
                    .ceil()
                    + 36.0)
                    .max(78.0),
            ),
            (
                custom_buf.as_str(),
                AccentColor::Custom,
                self.custom_accent_hex
                    .map(|h| {
                        rgb(
                            ((h >> 16) & 0xFF) as u8,
                            ((h >> 8) & 0xFF) as u8,
                            (h & 0xFF) as u8,
                        )
                    })
                    .unwrap_or_else(|| rgb(0x0F, 0x76, 0x6E)),
                (self
                    .painter
                    .measure_text_width(custom_buf.as_str(), FontStyle::Small)
                    .ceil()
                    + 36.0)
                    .max(122.0),
            ),
        ];

        // Compute wrap rows for pills
        let inner_w = (page.w - ROW_PAD_X * 2.0).max(120.0);
        let gap_x = 8.0;
        let gap_y = 8.0;
        let pill_h = 30.0;
        let mut rows = 1usize;
        let mut cur_x = 0.0f32;
        for (_, _, _, pw) in &pill_specs {
            let w = (*pw).min(inner_w);
            if cur_x > 0.0 && cur_x + w > inner_w {
                rows += 1;
                cur_x = w + gap_x;
            } else {
                cur_x += w + gap_x;
            }
        }
        let custom_open = self.accent_color == AccentColor::Custom;
        let card_h = 14.0
            + rows as f32 * pill_h
            + (rows.saturating_sub(1)) as f32 * gap_y
            + 14.0
            + if custom_open { 46.0 } else { 0.0 };
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, card_h);

        let mut x = card.x + ROW_PAD_X;
        let mut y = card.y + 14.0;
        for (label, accent, dot_color, pw) in pill_specs {
            let w = pw.min(inner_w);
            if x > card.x + ROW_PAD_X && x + w > card.x + card.w - ROW_PAD_X + 0.5 {
                x = card.x + ROW_PAD_X;
                y += pill_h + gap_y;
            }
            let pr = Rect::new(x, y, w, pill_h);
            let selected = self.accent_color == accent;
            let hovered =
                !self.any_overlay_open() && pr.contains(self.hover_pos.0, self.hover_pos.1);
            let bg = if selected {
                if t.mode == ThemeMode::Dark {
                    t.nav_active
                } else {
                    rgb(0xF3, 0xF4, 0xF6)
                }
            } else if hovered {
                t.hover
            } else {
                t.panel
            };
            self.painter.fill_rounded_rect(pr, 15.0, &bg);
            self.painter.stroke_rounded_rect(
                pr,
                15.0,
                if selected { 1.5 } else { 1.0 },
                if selected { &t.ink } else { &t.border },
            );
            if accent == AccentColor::Multi {
                self.painter.fill_circle(
                    pr.x + 12.0,
                    pr.y + pr.h * 0.5,
                    3.5,
                    &rgb(0x25, 0x63, 0xEB),
                );
                self.painter.fill_circle(
                    pr.x + 16.0,
                    pr.y + pr.h * 0.5,
                    3.5,
                    &rgb(0x10, 0xB9, 0x81),
                );
                self.painter.draw_text(
                    label,
                    Rect::new(pr.x + 23.0, pr.y, pr.w - 28.0, pr.h),
                    FontStyle::Small,
                    TextAlign::Left,
                    if selected { &t.text_1 } else { &t.text_2 },
                );
            } else {
                self.painter
                    .fill_circle(pr.x + 13.0, pr.y + pr.h * 0.5, 4.0, &dot_color);
                self.painter.draw_text(
                    label,
                    Rect::new(pr.x + 22.0, pr.y, pr.w - 28.0, pr.h),
                    FontStyle::Small,
                    TextAlign::Left,
                    if selected { &t.text_1 } else { &t.text_2 },
                );
            }
            self.push_hit(pr, UiAction::SetAccentColor(accent as u8));
            x += w + gap_x;
        }
        self.label_buf = custom_buf;

        if custom_open {
            let cy = y + pill_h + 12.0;
            self.painter.draw_line(
                card.x + ROW_PAD_X,
                cy - 4.0,
                card.x + card.w - ROW_PAD_X,
                cy - 4.0,
                1.0,
                &t.border,
            );
            self.painter.draw_text(
                ss.custom_hex_label,
                Rect::new(card.x + ROW_PAD_X, cy + 4.0, 140.0, 28.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
            let inp_w = 112.0;
            let btn_w = 56.0;
            let btn_r = Rect::new(card.x + card.w - ROW_PAD_X - btn_w, cy + 4.0, btn_w, 28.0);
            let inp_r = Rect::new(btn_r.x - 8.0 - inp_w, cy + 4.0, inp_w, 28.0);
            let focused = self.is_input_focused(FocusedInput::CustomAccent);
            let hex_txt = std::mem::take(&mut self.custom_accent_input);
            self.draw_text_input(TextInputSpec {
                rect: inp_r,
                text: &hex_txt,
                placeholder: "#0F766E",
                font: FontStyle::SmallMono,
                radius: 6.0,
                bg: t.subtle,
                border: if focused { t.ink } else { t.border },
                pad_left: 8.0,
                pad_right: 8.0,
                focused,
                alpha: 1.0,
                focus_action: Some(UiAction::FocusCustomAccentInput),
                clear_action: None,
            });
            self.custom_accent_input = hex_txt;
            self.draw_outline_btn(
                btn_r,
                ss.btn_apply,
                true,
                false,
                UiAction::ApplyCustomAccent,
            );
        }

        page.y += card_h + GROUP_GAP;
    }

    fn draw_appearance_typography_group(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_typography, None);
        let h1 = Self::grouped_row_height(page.w, 174.0);
        let h2 = Self::grouped_row_height(page.w, 196.0);
        let h3 = Self::grouped_row_height(page.w, 264.0);
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, h1 + h2 + h3);

        let mut ry = card.y;
        let c1 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h1,
            false,
            ss.row_font_scale_title,
            ss.row_font_scale_desc,
            (174.0, 30.0),
        );
        self.draw_segmented_control(
            c1,
            &[
                (
                    "95%",
                    self.font_scale_pct == 95,
                    UiAction::SetFontScalePct(95),
                ),
                (
                    "100%",
                    self.font_scale_pct == 100,
                    UiAction::SetFontScalePct(100),
                ),
                (
                    "110%",
                    self.font_scale_pct == 110,
                    UiAction::SetFontScalePct(110),
                ),
            ],
        );
        ry += h1;

        let c2 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h2,
            true,
            ss.row_density_title,
            ss.row_density_desc,
            (196.0, 30.0),
        );
        self.draw_segmented_control(
            c2,
            &[
                (
                    ss.density_compact,
                    self.row_density == 0,
                    UiAction::SetRowDensity(0),
                ),
                (
                    ss.density_standard,
                    self.row_density == 1,
                    UiAction::SetRowDensity(1),
                ),
                (
                    ss.density_comfortable,
                    self.row_density == 2,
                    UiAction::SetRowDensity(2),
                ),
            ],
        );
        ry += h2;

        let unit_desc = match self.byte_unit {
            ByteUnit::Legacy => ss.unit_desc_legacy,
            ByteUnit::BinaryIec => ss.unit_desc_iec,
            ByteUnit::DecimalSi => ss.unit_desc_si,
        };
        let c3 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h3,
            true,
            ss.row_byte_unit_title,
            unit_desc,
            (264.0, 30.0),
        );
        self.draw_segmented_control(
            c3,
            &[
                (
                    ss.unit_legacy,
                    self.byte_unit == ByteUnit::Legacy,
                    UiAction::SetByteUnit(ByteUnit::Legacy),
                ),
                (
                    ss.unit_iec,
                    self.byte_unit == ByteUnit::BinaryIec,
                    UiAction::SetByteUnit(ByteUnit::BinaryIec),
                ),
                (
                    ss.unit_si,
                    self.byte_unit == ByteUnit::DecimalSi,
                    UiAction::SetByteUnit(ByteUnit::DecimalSi),
                ),
            ],
        );

        page.y += h1 + h2 + h3 + GROUP_GAP;
    }

    // =========================================================================
    // Page 1: 桌面浮窗 (Screenshots 2, 3, 4, 5, 6)
    // =========================================================================

    fn draw_floating_pill_page(&mut self, page: &mut Rect, state: &AppState) {
        self.draw_floating_preview_stage(page, state);
        self.draw_floating_style_cards(page);
        self.draw_floating_material_metrics_card(page);
        self.draw_widget_metric_order_card(page, false, state);
        self.draw_floating_interaction_card(page);
    }

    fn draw_floating_preview_stage(&mut self, page: &mut Rect, state: &AppState) {
        let t = self.theme;
        let stacked_hdr = page.w < 540.0;
        let hdr_h = if stacked_hdr { 72.0 } else { 46.0 };
        let stage_h = 186.0;
        let card_h = hdr_h + stage_h + 14.0;
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, card_h);

        let ss = &velt_core::i18n::strings().ui_settings;
        // Card header row
        self.painter.draw_text(
            ss.pill_preview_title,
            Rect::new(card.x + ROW_PAD_X, card.y + 12.0, 132.0, 22.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );
        if page.w >= 460.0 {
            self.painter.draw_text(
                ss.pill_preview_sub,
                Rect::new(card.x + ROW_PAD_X + 128.0, card.y + 13.0, 180.0, 20.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        }

        let toggle_w = 148.0;
        let wall_w = 148.0;
        let (wall_r, toggle_r) = if stacked_hdr {
            (
                Rect::new(card.x + ROW_PAD_X, card.y + 38.0, wall_w, 26.0),
                Rect::new(
                    card.x + card.w - ROW_PAD_X - toggle_w,
                    card.y + 38.0,
                    toggle_w,
                    26.0,
                ),
            )
        } else {
            (
                Rect::new(
                    card.x + card.w - ROW_PAD_X - toggle_w - 8.0 - wall_w,
                    card.y + 10.0,
                    wall_w,
                    26.0,
                ),
                Rect::new(
                    card.x + card.w - ROW_PAD_X - toggle_w,
                    card.y + 10.0,
                    toggle_w,
                    26.0,
                ),
            )
        };
        self.draw_segmented_control(
            wall_r,
            &[
                (
                    ss.preview_light_bg,
                    !self.pill_preview_dark,
                    UiAction::SetPillPreviewDark(false),
                ),
                (
                    ss.preview_dark_bg,
                    self.pill_preview_dark,
                    UiAction::SetPillPreviewDark(true),
                ),
            ],
        );

        // Solid primary toggle button
        let pill_on = self.floating_pill_enabled;
        let btn_bg = if pill_on { t.ink } else { t.subtle };
        let btn_fg = if pill_on { t.panel } else { t.text_1 };
        self.painter.fill_rounded_rect(toggle_r, 6.0, &btn_bg);
        if !pill_on {
            self.painter
                .stroke_rounded_rect(toggle_r, 6.0, 1.0, &t.border);
        }
        self.painter.draw_text(
            if pill_on {
                ss.pill_btn_hide
            } else {
                ss.pill_btn_show
            },
            toggle_r,
            FontStyle::Small,
            TextAlign::Center,
            &btn_fg,
        );
        self.push_hit(toggle_r, UiAction::ToggleFloatingPill);

        // Dot-grid preview canvas
        let stage = Rect::new(
            card.x + ROW_PAD_X,
            card.y + hdr_h,
            card.w - ROW_PAD_X * 2.0,
            stage_h,
        );
        let stage_bg = if self.pill_preview_dark {
            rgb(0x13, 0x15, 0x1A)
        } else {
            rgb(0xF5, 0xF6, 0xF8)
        };
        let dot_col = if self.pill_preview_dark {
            rgba(0xFF, 0xFF, 0xFF, 0.10)
        } else {
            rgba(0x18, 0x18, 0x1B, 0.10)
        };
        self.painter.fill_rounded_rect(stage, 8.0, &stage_bg);
        self.painter.stroke_rounded_rect(stage, 8.0, 1.0, &t.border);

        // Vector dot-grid pattern
        let step = 16.0;
        let mut dy = stage.y + 12.0;
        while dy < stage.y + stage.h - 8.0 {
            let mut dx = stage.x + 12.0;
            while dx < stage.x + stage.w - 8.0 {
                self.painter.fill_circle(dx, dy, 0.9, &dot_col);
                dx += step;
            }
            dy += step;
        }

        // Render live floating pill widget centered in stage
        let metrics = self.live_preview_pill_metrics(state);
        let cfg = PillDisplayConfig {
            style: PillStyle::from_u8(self.floating_pill_style),
            surface: self.floating_pill_surface,
            byte_unit: self.byte_unit,
            metrics: self.floating_pill_metrics,
            show_bars: self.floating_pill_show_bars,
            net_speed_order: self.widget_net_speed_order,
            metric_order: self.widget_metric_order,
            density: self.widget_density,
            opacity_pct: self.floating_pill_opacity,
            show_labels: self.widget_show_labels,
        };
        let (pw, ph) = pill_dimensions(&cfg, metrics.gpu_pct.is_some(), metrics.disk_pct.is_some());
        let pill_rect = Rect::new(
            (stage.x + (stage.w - pw) * 0.5).floor(),
            (stage.y + (stage.h - ph) * 0.5).floor(),
            pw.min(stage.w - 16.0),
            ph.min(stage.h - 16.0),
        );
        let mut preview_theme = if self.pill_preview_dark {
            Theme::dark()
        } else {
            Theme::light()
        };
        preview_theme.accent = t.accent;
        preview_theme.accent_soft = t.accent_soft;

        // Soft drop shadow behind preview widget
        let shadow_r = match cfg.style {
            PillStyle::Compact => pill_rect.h * 0.5,
            PillStyle::Micro => 12.0,
            PillStyle::Card | PillStyle::Ring => 14.0,
        };
        let shadow_col = if self.pill_preview_dark {
            rgba(0x00, 0x00, 0x00, 0.45)
        } else {
            rgba(0x0F, 0x17, 0x2A, 0.08)
        };
        self.painter.fill_rounded_rect(
            Rect::new(pill_rect.x, pill_rect.y + 4.0, pill_rect.w, pill_rect.h),
            shadow_r,
            &shadow_col,
        );

        let mut text_buf = std::mem::take(&mut self.label_buf);
        let clip_stage = self.painter.push_clip(stage);
        draw_floating_pill_widget(
            &self.painter,
            &preview_theme,
            pill_rect,
            &cfg,
            metrics,
            metrics.cpu_pct.unwrap_or_default(),
            metrics.mem_pct,
            &mut text_buf,
            None,
            None,
        );
        drop(clip_stage);
        self.label_buf = text_buf;

        page.y += card_h + GROUP_GAP;
    }

    fn live_preview_pill_metrics(&self, state: &AppState) -> PillMetrics {
        if let Some(snap) = &state.latest {
            let mut spark = [0.0f32; 16];
            let mut full = [0.0f32; 60];
            let slice = state.cpu_history.copy_values(&mut full);
            let start = slice.len().saturating_sub(16);
            for (dst, src) in spark.iter_mut().zip(slice[start..].iter()) {
                *dst = *src;
            }
            let mem_pct = if snap.summary.memory_total_bytes > 0 {
                (snap.summary.memory_used_bytes as f64 / snap.summary.memory_total_bytes as f64
                    * 100.0) as f32
            } else {
                0.0
            };
            let gpu_pct = if snap.summary.telemetry_pending || snap.summary.gpu_name.is_empty() {
                None
            } else {
                snap.summary.gpus.first().map(|g| g.utilization_percent)
            };
            let network = snap.summary.network_rates();
            PillMetrics {
                cpu_pct: snap.summary.cpu_rate(),
                mem_pct,
                mem_used_bytes: snap.summary.memory_used_bytes,
                rx_bps: network.map(|(rx, _)| rx),
                tx_bps: network.map(|(_, tx)| tx),
                gpu_pct,
                npu_pct: snap.summary.npus.first().map(|n| n.utilization_percent),
                disk_pct: Some(snap.summary.disk_active_percent),
                temp_celsius: snap.summary.gpus.first().and_then(|g| g.temp_celsius),
                cpu_spark: spark,
            }
        } else {
            PillMetrics {
                cpu_pct: Some(23.0),
                mem_pct: 52.0,
                mem_used_bytes: 16_600_000_000,
                rx_bps: Some(4_400_000),
                tx_bps: Some(310_000),
                gpu_pct: Some(18.0),
                npu_pct: Some(4.0),
                disk_pct: Some(9.0),
                temp_celsius: Some(54),
                cpu_spark: [
                    18.0, 22.0, 19.0, 26.0, 31.0, 25.0, 28.0, 21.0, 24.0, 29.0, 33.0, 27.0, 24.0,
                    22.0, 25.0, 23.0,
                ],
            }
        }
    }

    fn draw_floating_style_cards(&mut self, page: &mut Rect) {
        let i18n = velt_core::i18n::strings();
        let ss = &i18n.ui_settings;
        let sp = &i18n.ui_pill;
        self.draw_group_header(page, ss.group_pill_style, None);
        let t = self.theme;
        let cols = if page.w >= 560.0 { 4 } else { 2 };
        let gap = 10.0;
        let card_w = ((page.w - gap * (cols - 1) as f32) / cols as f32).floor();
        let card_h = 116.0;
        let styles = [
            (0u8, sp.style_compact, ss.pill_desc_compact),
            (1u8, sp.style_card, ss.pill_desc_card),
            (2u8, sp.style_micro, ss.pill_desc_micro),
            (3u8, sp.style_ring, ss.pill_desc_ring),
        ];

        for (i, (id, title, desc)) in styles.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let cr = Rect::new(
                page.x + col as f32 * (card_w + gap),
                page.y + row as f32 * (card_h + gap),
                card_w,
                card_h,
            );
            let selected = self.floating_pill_style == *id;
            let hovered =
                !self.any_overlay_open() && cr.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.fill_rounded_rect(cr, CARD_RADIUS, &t.panel);
            self.painter.stroke_rounded_rect(
                cr,
                CARD_RADIUS,
                if selected { 1.6 } else { 1.0 },
                if selected {
                    &t.ink
                } else if hovered {
                    &t.border_strong
                } else {
                    &t.border
                },
            );
            #[cfg(test)]
            self.settings_row_bounds.borrow_mut().push(cr);

            // Mini schematic preview box
            let pre = Rect::new(cr.x + 10.0, cr.y + 10.0, cr.w - 20.0, 50.0);
            self.painter.fill_rounded_rect(pre, 6.0, &t.subtle);
            self.draw_style_card_schematic(pre, *id);

            self.painter.draw_text(
                title,
                Rect::new(cr.x + 10.0, cr.y + 68.0, cr.w - 20.0, 18.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                desc,
                Rect::new(cr.x + 10.0, cr.y + 88.0, cr.w - 20.0, 18.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            self.push_hit(cr, UiAction::SetFloatingPillStyle(*id));
        }

        let rows = 4usize.div_ceil(cols);
        page.y += rows as f32 * card_h + (rows.saturating_sub(1)) as f32 * gap + GROUP_GAP;
    }

    fn draw_style_card_schematic(&self, pre: Rect, style: u8) {
        let t = self.theme;
        let cx = pre.x + pre.w * 0.5;
        let cy = pre.y + pre.h * 0.5;
        match style {
            0 => {
                // Capsule pill
                let w = (pre.w * 0.78).min(96.0);
                let h = 18.0;
                let r = Rect::new(cx - w * 0.5, cy - h * 0.5, w, h);
                self.painter.fill_rounded_rect(r, 9.0, &t.panel);
                self.painter
                    .stroke_rounded_rect(r, 9.0, 1.0, &t.border_strong);
                self.painter.fill_circle(r.x + 9.0, cy, 2.5, &t.accent);
                self.painter.fill_rounded_rect(
                    Rect::new(r.x + 16.0, cy - 2.0, (w - 30.0) * 0.45, 4.0),
                    2.0,
                    &t.accent,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(
                        r.x + 16.0 + (w - 30.0) * 0.55,
                        cy - 2.0,
                        (w - 30.0) * 0.35,
                        4.0,
                    ),
                    2.0,
                    &t.text_3,
                );
            }
            1 => {
                // Card panel
                let w = (pre.w * 0.68).min(82.0);
                let h = 34.0;
                let r = Rect::new(cx - w * 0.5, cy - h * 0.5, w, h);
                self.painter.fill_rounded_rect(r, 6.0, &t.panel);
                self.painter
                    .stroke_rounded_rect(r, 6.0, 1.0, &t.border_strong);
                self.painter.draw_line(
                    r.x + 8.0,
                    r.y + 18.0,
                    r.x + 18.0,
                    r.y + 12.0,
                    1.4,
                    &t.accent,
                );
                self.painter.draw_line(
                    r.x + 18.0,
                    r.y + 12.0,
                    r.x + 28.0,
                    r.y + 16.0,
                    1.4,
                    &t.accent,
                );
                self.painter.draw_line(
                    r.x + 28.0,
                    r.y + 16.0,
                    r.x + 38.0,
                    r.y + 9.0,
                    1.4,
                    &t.accent,
                );
                self.painter
                    .stroke_circle(r.x + w - 15.0, r.y + 14.0, 6.5, 1.8, &t.accent);
                self.painter.draw_line(
                    r.x + 6.0,
                    r.y + h - 8.0,
                    r.x + w - 6.0,
                    r.y + h - 8.0,
                    1.0,
                    &t.border,
                );
            }
            2 => {
                // Micro bar
                let w = (pre.w * 0.84).min(104.0);
                let h = 14.0;
                let r = Rect::new(cx - w * 0.5, cy - h * 0.5, w, h);
                self.painter.fill_rounded_rect(r, 4.0, &t.panel);
                self.painter
                    .stroke_rounded_rect(r, 4.0, 1.0, &t.border_strong);
                self.painter.fill_rounded_rect(
                    Rect::new(r.x + 4.0, r.y + h - 3.5, w * 0.55, 2.0),
                    1.0,
                    &t.accent,
                );
            }
            _ => {
                // Ring gauges
                let w = (pre.w * 0.64).min(78.0);
                let h = 34.0;
                let r = Rect::new(cx - w * 0.5, cy - h * 0.5, w, h);
                self.painter.fill_rounded_rect(r, 7.0, &t.panel);
                self.painter
                    .stroke_rounded_rect(r, 7.0, 1.0, &t.border_strong);
                self.painter.draw_arc_gauge(
                    r.x + w * 0.30,
                    cy + 1.0,
                    9.0,
                    2.2,
                    58.0,
                    t.border,
                    t.ink,
                );
                self.painter.draw_arc_gauge(
                    r.x + w * 0.70,
                    cy + 1.0,
                    9.0,
                    2.2,
                    74.0,
                    t.border,
                    t.text_2,
                );
            }
        }
    }

    fn draw_floating_material_metrics_card(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_pill_surface, None);
        let h1 = Self::grouped_row_height(page.w, 240.0);
        let h2 = Self::grouped_row_height(page.w, 240.0);
        let h3 = Self::grouped_row_height(page.w, 224.0);
        let h4 = Self::grouped_row_height(page.w, 212.0);
        let h5 = Self::grouped_row_height(page.w, 34.0);
        let h6 = Self::grouped_row_height(page.w, 34.0);
        let total_h = h1 + h2 + h3 + h4 + h5 + h6;
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, total_h);

        let mut ry = card.y;
        // Row 1: Surface material
        let c1 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h1,
            false,
            ss.row_surface_title,
            ss.row_surface_desc,
            (240.0, 30.0),
        );
        self.draw_segmented_control(
            c1,
            &[
                (
                    ss.surface_theme,
                    self.floating_pill_surface == PillSurface::FollowTheme,
                    UiAction::SetFloatingPillSurface(PillSurface::FollowTheme),
                ),
                (
                    ss.surface_frosted,
                    self.floating_pill_surface == PillSurface::Frosted,
                    UiAction::SetFloatingPillSurface(PillSurface::Frosted),
                ),
                (
                    ss.surface_obsidian,
                    self.floating_pill_surface == PillSurface::CarbonDark,
                    UiAction::SetFloatingPillSurface(PillSurface::CarbonDark),
                ),
            ],
        );
        ry += h1;

        // Row 2: Size & Density (synced across Floating Pill & Taskbar)
        let c2 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h2,
            true,
            ss.row_widget_density_title,
            ss.row_widget_density_desc,
            (240.0, 30.0),
        );
        self.draw_segmented_control(
            c2,
            &[
                (
                    ss.widget_density_compact,
                    self.widget_density == WidgetDensity::Compact,
                    UiAction::SetWidgetDensity(WidgetDensity::Compact),
                ),
                (
                    ss.widget_density_standard,
                    self.widget_density == WidgetDensity::Standard,
                    UiAction::SetWidgetDensity(WidgetDensity::Standard),
                ),
                (
                    ss.widget_density_comfortable,
                    self.widget_density == WidgetDensity::Comfortable,
                    UiAction::SetWidgetDensity(WidgetDensity::Comfortable),
                ),
            ],
        );
        ry += h2;

        // Row 3: Background Opacity (4 clean preset pills: 70%, 85%, 95%, 100%)
        let c3 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h3,
            true,
            ss.row_opacity_title,
            ss.row_opacity_desc,
            (224.0, 30.0),
        );
        self.draw_segmented_control(
            c3,
            &[
                (
                    "70%",
                    self.floating_pill_opacity <= 77,
                    UiAction::SetFloatingPillOpacity(70),
                ),
                (
                    "85%",
                    (78..=89).contains(&self.floating_pill_opacity),
                    UiAction::SetFloatingPillOpacity(85),
                ),
                (
                    "95%",
                    (90..=97).contains(&self.floating_pill_opacity),
                    UiAction::SetFloatingPillOpacity(95),
                ),
                (
                    "100%",
                    self.floating_pill_opacity >= 98,
                    UiAction::SetFloatingPillOpacity(100),
                ),
            ],
        );
        ry += h3;

        // Row 4: Network Speed Order (Issue #24: Upload Top / Download Top)
        let c4 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h4,
            true,
            ss.row_net_order_title,
            ss.row_net_order_desc,
            (212.0, 30.0),
        );
        self.draw_segmented_control(
            c4,
            &[
                (
                    ss.net_order_upload_top,
                    self.widget_net_speed_order == NetSpeedOrder::UploadTop,
                    UiAction::SetWidgetNetSpeedOrder(NetSpeedOrder::UploadTop),
                ),
                (
                    ss.net_order_download_top,
                    self.widget_net_speed_order == NetSpeedOrder::DownloadTop,
                    UiAction::SetWidgetNetSpeedOrder(NetSpeedOrder::DownloadTop),
                ),
            ],
        );
        ry += h4;

        // Row 5: Show Metric Labels
        let c5 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h5,
            true,
            ss.row_widget_labels_title,
            ss.row_widget_labels_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c5,
            self.widget_show_labels,
            UiAction::ToggleWidgetShowLabels,
        );
        ry += h5;

        // Row 6: Show Bars & Sparklines
        let c6 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h6,
            true,
            ss.row_pill_bars_title,
            ss.row_pill_bars_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c6,
            self.floating_pill_show_bars,
            UiAction::ToggleFloatingPillShowBars,
        );

        page.y += total_h + GROUP_GAP;
    }

    fn draw_widget_metric_order_card(
        &mut self,
        page: &mut Rect,
        is_taskbar: bool,
        state: &AppState,
    ) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(
            page,
            ss.group_metric_order,
            Some(ss.group_metric_order_hint),
        );
        let t = self.theme;
        let supported_mask = if is_taskbar {
            TASKBAR_SUPPORTED_METRICS
        } else {
            FLOATING_SUPPORTED_METRICS
        };
        let active_metrics = if is_taskbar {
            self.taskbar_display_metrics
        } else {
            self.floating_pill_metrics
        };
        let enabled_count = active_metrics.count_within(supported_mask);
        let order = self.widget_metric_order;
        let mut visible_metrics = [WidgetMetric::Cpu; velt_core::WIDGET_METRIC_COUNT];
        let mut row_count = 0usize;
        for &m in order.as_slice() {
            if (m.bit() & supported_mask) != 0 && row_count < velt_core::WIDGET_METRIC_COUNT {
                visible_metrics[row_count] = m;
                row_count += 1;
            }
        }
        let row_h = 42.0;
        let card_h = row_count as f32 * row_h;
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, card_h);
        let grip_cx = card.x + ROW_PAD_X + 4.0;
        let grip_end_x = card.x + ROW_PAD_X + 16.0;
        let checkbox_x = card.x + ROW_PAD_X + 22.0;
        let checkbox_w = 16.0;
        self.metric_order_card = Some(MetricOrderCardLayout {
            card,
            row_h,
            is_taskbar,
            row_count,
            metrics: visible_metrics,
            checkbox_x,
            checkbox_w,
            grip_end_x,
        });

        let preview_metrics = is_taskbar.then(|| self.live_preview_pill_metrics(state));
        let active_drag = self
            .metric_order_drag
            .filter(|d| d.active && d.is_taskbar == is_taskbar);

        let mut ry = card.y;
        for (visible_idx, &metric) in visible_metrics[..row_count].iter().enumerate() {
            let bit = metric.bit();
            if visible_idx > 0 {
                self.painter.draw_line(
                    card.x + ROW_PAD_X,
                    ry + 0.5,
                    card.x + card.w - ROW_PAD_X,
                    ry + 0.5,
                    1.0,
                    &t.border,
                );
            }
            #[cfg(test)]
            self.settings_row_bounds
                .borrow_mut()
                .push(Rect::new(card.x, ry, card.w, row_h));

            let enabled = active_metrics.has(bit);
            let locked_last = enabled && enabled_count <= 1;
            let is_drag_source = active_drag.is_some_and(|d| d.metric == metric);
            let row_rect = Rect::new(card.x + 6.0, ry + 3.0, card.w - 12.0, row_h - 6.0);
            let cb = Rect::new(
                checkbox_x,
                ry + (row_h - checkbox_w) * 0.5,
                checkbox_w,
                checkbox_w,
            );
            let cb_hit = Rect::new(cb.x - 4.0, ry + 5.0, cb.w + 8.0, row_h - 10.0);
            let row_hovered = active_drag.is_none()
                && !self.any_overlay_open()
                && row_rect.contains(self.hover_pos.0, self.hover_pos.1);
            let cb_hovered = row_hovered && cb_hit.contains(self.hover_pos.0, self.hover_pos.1);

            if is_drag_source {
                let slot_r = Rect::new(card.x + 8.0, ry + 4.0, card.w - 16.0, row_h - 8.0);
                self.painter.fill_rounded_rect(slot_r, 6.0, &t.subtle);
                self.painter
                    .stroke_rounded_rect(slot_r, 6.0, 1.0, &t.border);
            } else if row_hovered {
                self.painter.fill_rounded_rect(row_rect, 6.0, &t.hover);
            }

            self.draw_metric_order_row_content(
                card.x,
                card.w,
                ry,
                row_h,
                grip_cx,
                checkbox_x,
                checkbox_w,
                metric,
                is_taskbar,
                enabled,
                locked_last,
                row_hovered,
                cb_hovered,
                is_drag_source,
                false,
                preview_metrics,
            );

            if !locked_last && active_drag.is_none() {
                let action = if is_taskbar {
                    UiAction::ToggleTaskbarDisplayMetric(bit)
                } else {
                    UiAction::ToggleFloatingPillMetric(bit)
                };
                self.push_hit(cb_hit, action);
            }

            ry += row_h;
        }

        // Active drag overlay: lifted ghost row + 2px accent insertion indicator bar on top
        if let Some(drag) = active_drag {
            let ghost_y = (drag.current_y - drag.pointer_offset_y)
                .clamp(card.y - 4.0, card.y + card_h - row_h + 4.0);
            let ghost_r = Rect::new(card.x + 4.0, ghost_y + 2.0, card.w - 8.0, row_h - 4.0);
            let shadow_col = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: if t.mode == ThemeMode::Dark {
                    0.36
                } else {
                    0.12
                },
            };
            self.painter.fill_rounded_rect(
                Rect::new(ghost_r.x, ghost_r.y + 3.0, ghost_r.w, ghost_r.h),
                8.0,
                &shadow_col,
            );
            self.painter.fill_rounded_rect(ghost_r, 7.0, &t.panel);
            self.painter.fill_rounded_rect(ghost_r, 7.0, &t.accent_soft);
            self.painter
                .stroke_rounded_rect(ghost_r, 7.0, 1.5, &t.accent);

            let enabled = active_metrics.has(drag.metric.bit());
            let locked_last = enabled && enabled_count <= 1;
            self.draw_metric_order_row_content(
                card.x,
                card.w,
                ghost_y,
                row_h,
                grip_cx,
                checkbox_x,
                checkbox_w,
                drag.metric,
                is_taskbar,
                enabled,
                locked_last,
                false,
                false,
                false,
                true,
                preview_metrics,
            );

            // Draw the 2px accent insertion indicator on top so the exact drop gap is always visible.
            let line_y = (card.y + drag.target_insert_idx as f32 * row_h)
                .clamp(card.y + 1.0, card.y + card_h - 1.0);
            let bar_x = card.x + 12.0;
            let bar_w = (card.w - 24.0).max(20.0);
            self.painter.fill_rounded_rect(
                Rect::new(bar_x, line_y - 1.0, bar_w, 2.0),
                1.0,
                &t.accent,
            );
            self.painter.fill_circle(bar_x, line_y, 3.0, &t.accent);
            self.painter
                .fill_circle(bar_x + bar_w, line_y, 3.0, &t.accent);
        }

        page.y += card_h + GROUP_GAP;
    }

    fn draw_drag_grip_dots(
        &self,
        cx: f32,
        cy: f32,
        color: &windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    ) {
        const DX: [f32; 2] = [-2.5, 2.5];
        const DY: [f32; 3] = [-4.5, 0.0, 4.5];
        for &dy in &DY {
            for &dx in &DX {
                self.painter.fill_circle(cx + dx, cy + dy, 1.25, color);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_metric_order_row_content(
        &mut self,
        card_x: f32,
        card_w: f32,
        ry: f32,
        row_h: f32,
        grip_cx: f32,
        checkbox_x: f32,
        checkbox_w: f32,
        metric: WidgetMetric,
        is_taskbar: bool,
        enabled: bool,
        locked_last: bool,
        row_hovered: bool,
        cb_hovered: bool,
        dimmed_source: bool,
        is_ghost: bool,
        preview_metrics: Option<PillMetrics>,
    ) {
        let ss = &velt_core::i18n::strings().ui_settings;
        let t = self.theme;
        let cy = ry + row_h * 0.5;

        // 6-dot drag grip handle (leftmost)
        let grip_col = if is_ghost {
            &t.accent
        } else if dimmed_source {
            &t.border_strong
        } else if row_hovered {
            &t.text_2
        } else {
            &t.text_3
        };
        self.draw_drag_grip_dots(grip_cx, cy, grip_col);

        // Checkbox indicator
        let cb = Rect::new(
            checkbox_x,
            ry + (row_h - checkbox_w) * 0.5,
            checkbox_w,
            checkbox_w,
        );
        if enabled {
            let fill = if dimmed_source {
                t.border_strong
            } else if locked_last {
                t.text_3
            } else {
                t.ink
            };
            self.painter.fill_rounded_rect(cb, 4.0, &fill);
            self.draw_checkmark(cb.x + 8.0, cb.y + 8.0, &t.panel);
        } else {
            self.painter.fill_rounded_rect(cb, 4.0, &t.subtle);
            self.painter.stroke_rounded_rect(
                cb,
                4.0,
                1.0,
                if dimmed_source {
                    &t.border
                } else if cb_hovered {
                    &t.ink
                } else {
                    &t.border_strong
                },
            );
        }

        let (title, tag) = match metric {
            WidgetMetric::Cpu => (ss.metric_row_cpu, "CPU"),
            WidgetMetric::Memory => (ss.metric_row_mem, "MEM"),
            WidgetMetric::Network => (ss.metric_row_net, "NET"),
            WidgetMetric::Gpu => (ss.metric_row_gpu, "GPU"),
            WidgetMetric::Disk => (ss.metric_row_disk, "DSK"),
            WidgetMetric::Npu => (ss.metric_row_npu, "NPU"),
            WidgetMetric::Temperature => (ss.metric_row_temp, "TEMP"),
        };

        let badge_w = if is_taskbar { 64.0 } else { 44.0 };
        let badge_r = Rect::new(
            card_x + card_w - ROW_PAD_X - badge_w,
            ry + (row_h - 20.0) * 0.5,
            badge_w,
            20.0,
        );
        let title_x = cb.x + cb.w + 10.0;
        let title_w = (badge_r.x - title_x - 12.0).max(60.0);
        let title_color = if dimmed_source {
            &t.text_3
        } else if enabled || is_ghost {
            &t.text_1
        } else {
            &t.text_3
        };
        self.painter.draw_text(
            title,
            Rect::new(title_x, ry, title_w, row_h),
            if enabled || is_ghost {
                FontStyle::BodyMedium
            } else {
                FontStyle::Body
            },
            TextAlign::Left,
            title_color,
        );

        // Right-aligned read-only value/tag pill
        let pill_bg = if is_ghost { &t.panel } else { &t.subtle };
        self.painter.fill_rounded_rect(badge_r, 5.0, pill_bg);
        if is_ghost {
            self.painter
                .stroke_rounded_rect(badge_r, 5.0, 1.0, &t.border);
        }
        let pill_fg = if dimmed_source {
            &t.text_3
        } else if enabled {
            &t.text_2
        } else {
            &t.text_3
        };
        if let Some(pm) = preview_metrics {
            let mut buf = std::mem::take(&mut self.label_buf);
            buf.clear();
            match metric {
                WidgetMetric::Cpu => {
                    if let Some(c) = pm.cpu_pct {
                        let _ = write!(&mut buf, "{c:.0}%");
                    } else {
                        buf.push('—');
                    }
                }
                WidgetMetric::Memory => {
                    let _ = write!(&mut buf, "{:.0}%", pm.mem_pct);
                }
                WidgetMetric::Network => {
                    buf.push_str(net_speed_order_badge(self.widget_net_speed_order));
                }
                WidgetMetric::Gpu => {
                    let _ = write!(&mut buf, "{:.0}%", pm.gpu_pct.unwrap_or(0.0));
                }
                WidgetMetric::Disk => {
                    let _ = write!(&mut buf, "{:.0}%", pm.disk_pct.unwrap_or(0.0));
                }
                _ => buf.push_str(tag),
            }
            self.painter.draw_text(
                &buf,
                badge_r,
                FontStyle::SmallMono,
                TextAlign::Center,
                pill_fg,
            );
            self.label_buf = buf;
        } else {
            let badge_txt = if metric == WidgetMetric::Network {
                net_speed_order_badge(self.widget_net_speed_order)
            } else {
                tag
            };
            self.painter.draw_text(
                badge_txt,
                badge_r,
                FontStyle::SmallMono,
                TextAlign::Center,
                pill_fg,
            );
        }
    }

    fn draw_floating_interaction_card(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_pill_interact, None);
        let h1 = Self::grouped_row_height(page.w, 264.0);
        let h2 = Self::grouped_row_height(page.w, 34.0);
        let h3 = Self::grouped_row_height(page.w, 34.0);
        let h4 = Self::grouped_row_height(page.w, 34.0);
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, h1 + h2 + h3 + h4);

        let mut ry = card.y;
        let c1 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h1,
            false,
            ss.row_dblclick_title,
            ss.row_dblclick_desc,
            (264.0, 30.0),
        );
        self.draw_segmented_control(
            c1,
            &[
                (
                    ss.dbl_open_main,
                    self.floating_pill_dblclick == PillDoubleClickAction::OpenMain,
                    UiAction::SetFloatingPillDblClick(PillDoubleClickAction::OpenMain),
                ),
                (
                    ss.dbl_clean_mem,
                    self.floating_pill_dblclick == PillDoubleClickAction::CleanMemory,
                    UiAction::SetFloatingPillDblClick(PillDoubleClickAction::CleanMemory),
                ),
                (
                    ss.dbl_cycle_style,
                    self.floating_pill_dblclick == PillDoubleClickAction::CycleStyle,
                    UiAction::SetFloatingPillDblClick(PillDoubleClickAction::CycleStyle),
                ),
            ],
        );
        ry += h1;

        let c2 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h2,
            true,
            ss.row_lock_pos_title,
            ss.row_lock_pos_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c2,
            self.floating_pill_locked,
            UiAction::ToggleFloatingPillLocked,
        );
        ry += h2;

        let c3 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h3,
            true,
            ss.row_snap_edge_title,
            ss.row_snap_edge_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c3,
            self.floating_pill_snap_edge,
            UiAction::ToggleFloatingPillSnapEdge,
        );
        ry += h3;

        let c4 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h4,
            true,
            ss.row_click_through_title,
            ss.row_click_through_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c4,
            self.pill_click_through,
            UiAction::TogglePillClickThrough,
        );

        page.y += h1 + h2 + h3 + h4 + GROUP_GAP;
    }

    // =========================================================================
    // Page 2: 状态栏与托盘 (Screenshot 7)
    // =========================================================================

    fn draw_taskbar_tray_page(&mut self, page: &mut Rect, state: &AppState) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_taskbar, Some(ss.group_taskbar_hint));
        let t = self.theme;
        let h1 = Self::grouped_row_height(page.w, 34.0);
        let h2 = Self::grouped_row_height(page.w, 240.0);
        let h2b = Self::grouped_row_height(page.w, 224.0);
        let h3 = Self::grouped_row_height(page.w, 174.0);
        let h4 = Self::grouped_row_height(page.w, 212.0);
        let h5 = Self::grouped_row_height(page.w, 34.0);
        let card =
            self.draw_grouped_card_shell(page.x, page.y, page.w, h1 + h2 + h2b + h3 + h4 + h5);

        let mut ry = card.y;
        let c1 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h1,
            false,
            ss.row_taskbar_enable_title,
            ss.row_taskbar_enable_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c1,
            self.taskbar_display_enabled,
            UiAction::ToggleTaskbarDisplay,
        );
        ry += h1;

        let c2 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h2,
            true,
            ss.row_taskbar_layout_title,
            ss.row_taskbar_layout_desc,
            (240.0, 30.0),
        );
        self.draw_segmented_control(
            c2,
            &[
                (
                    ss.layout_single,
                    self.taskbar_layout_mode == TaskbarLayoutMode::CompactSingle,
                    UiAction::SetTaskbarLayoutMode(TaskbarLayoutMode::CompactSingle),
                ),
                (
                    ss.layout_double,
                    self.taskbar_layout_mode == TaskbarLayoutMode::DualRow,
                    UiAction::SetTaskbarLayoutMode(TaskbarLayoutMode::DualRow),
                ),
                (
                    ss.layout_split,
                    self.taskbar_layout_mode == TaskbarLayoutMode::SplitDual,
                    UiAction::SetTaskbarLayoutMode(TaskbarLayoutMode::SplitDual),
                ),
            ],
        );
        ry += h2;

        let c2b = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h2b,
            true,
            ss.row_taskbar_font_scale_title,
            ss.row_taskbar_font_scale_desc,
            (224.0, 30.0),
        );
        self.draw_segmented_control(
            c2b,
            &[
                (
                    "100%",
                    self.taskbar_font_scale_pct == 100,
                    UiAction::SetTaskbarFontScale(100),
                ),
                (
                    "115%",
                    self.taskbar_font_scale_pct == 115,
                    UiAction::SetTaskbarFontScale(115),
                ),
                (
                    "130%",
                    self.taskbar_font_scale_pct == 130,
                    UiAction::SetTaskbarFontScale(130),
                ),
                (
                    "150%",
                    self.taskbar_font_scale_pct == 150,
                    UiAction::SetTaskbarFontScale(150),
                ),
            ],
        );
        ry += h2b;

        let c3 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h3,
            true,
            ss.row_taskbar_dock_title,
            ss.row_taskbar_dock_desc,
            (174.0, 30.0),
        );
        self.draw_segmented_control(
            c3,
            &[
                (
                    ss.dock_left,
                    self.taskbar_display_side == 0,
                    UiAction::SetTaskbarDisplaySide(0),
                ),
                (
                    ss.dock_center,
                    self.taskbar_display_side == 1,
                    UiAction::SetTaskbarDisplaySide(1),
                ),
                (
                    ss.dock_right,
                    self.taskbar_display_side == 2,
                    UiAction::SetTaskbarDisplaySide(2),
                ),
            ],
        );
        ry += h3;

        // Row 4: Network Speed Order (synced across Floating Pill & Taskbar)
        let c4 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h4,
            true,
            ss.row_net_order_title,
            ss.row_net_order_desc,
            (212.0, 30.0),
        );
        self.draw_segmented_control(
            c4,
            &[
                (
                    ss.net_order_upload_top,
                    self.widget_net_speed_order == NetSpeedOrder::UploadTop,
                    UiAction::SetWidgetNetSpeedOrder(NetSpeedOrder::UploadTop),
                ),
                (
                    ss.net_order_download_top,
                    self.widget_net_speed_order == NetSpeedOrder::DownloadTop,
                    UiAction::SetWidgetNetSpeedOrder(NetSpeedOrder::DownloadTop),
                ),
            ],
        );
        ry += h4;

        let c5 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h5,
            true,
            ss.row_taskbar_tray_preview_title,
            ss.row_taskbar_tray_preview_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c5,
            self.taskbar_show_tray_preview,
            UiAction::ToggleTaskbarShowTrayPreview,
        );
        page.y += h1 + h2 + h2b + h3 + h4 + h5 + GROUP_GAP;

        self.draw_widget_metric_order_card(page, true, state);

        // System tray dynamic icon 4 cards
        self.draw_group_header(page, ss.group_tray_icon, Some(ss.group_tray_icon_hint));
        let cols = if page.w >= 540.0 { 4 } else { 2 };
        let gap = 10.0;
        let card_w = ((page.w - gap * (cols - 1) as f32) / cols as f32).floor();
        let card_h = 84.0;
        let tray_styles = [
            (TrayIconStyle::AppIcon, ss.tray_app_title, ss.tray_app_desc),
            (
                TrayIconStyle::Sparkline,
                ss.tray_spark_title,
                ss.tray_spark_desc,
            ),
            (TrayIconStyle::Bar, ss.tray_bar_title, ss.tray_bar_desc),
            (TrayIconStyle::Number, ss.tray_num_title, ss.tray_num_desc),
        ];
        for (i, (style, title, desc)) in tray_styles.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let cr = Rect::new(
                page.x + col as f32 * (card_w + gap),
                page.y + row as f32 * (card_h + gap),
                card_w,
                card_h,
            );
            let selected = self.tray_icon_style == *style;
            let hovered =
                !self.any_overlay_open() && cr.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.fill_rounded_rect(cr, CARD_RADIUS, &t.panel);
            self.painter.stroke_rounded_rect(
                cr,
                CARD_RADIUS,
                if selected { 1.6 } else { 1.0 },
                if selected {
                    &t.ink
                } else if hovered {
                    &t.border_strong
                } else {
                    &t.border
                },
            );
            #[cfg(test)]
            self.settings_row_bounds.borrow_mut().push(cr);

            let icon_box = Rect::new(cr.x + 12.0, cr.y + 12.0, 26.0, 26.0);
            if *style == TrayIconStyle::Number {
                self.painter
                    .fill_rounded_rect(icon_box, 6.0, &rgb(0x18, 0x18, 0x1B));
            } else {
                self.painter.fill_rounded_rect(icon_box, 6.0, &t.subtle);
                self.painter
                    .stroke_rounded_rect(icon_box, 6.0, 1.0, &t.border);
            }
            self.draw_tray_style_mini_icon(icon_box, *style);

            if selected {
                self.draw_checkmark(cr.x + cr.w - 16.0, cr.y + 24.0, &t.ink);
            }
            self.painter.draw_text(
                title,
                Rect::new(cr.x + 12.0, cr.y + 44.0, cr.w - 24.0, 18.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                desc,
                Rect::new(cr.x + 12.0, cr.y + 62.0, cr.w - 24.0, 16.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            self.push_hit(cr, UiAction::SetTrayIconStyle(*style));
        }
        let rows = 4usize.div_ceil(cols);
        page.y += rows as f32 * card_h + (rows.saturating_sub(1)) as f32 * gap + GROUP_GAP;
    }

    fn draw_tray_style_mini_icon(&self, r: Rect, style: TrayIconStyle) {
        let t = self.theme;
        let white = rgb(0xF8, 0xFA, 0xFC);
        let dark = t.ink;
        let muted = t.text_2;
        match style {
            TrayIconStyle::AppIcon => {
                // Classic Velt four-bar pulse wave mark
                let heights = [5.0, 12.0, 8.0, 4.0];
                let x0 = r.x + 6.5;
                let cy = r.y + r.h * 0.5;
                for (i, h) in heights.into_iter().enumerate() {
                    self.painter.fill_rounded_rect(
                        Rect::new(x0 + i as f32 * 3.6, cy - h * 0.5, 2.2, h),
                        1.1,
                        &dark,
                    );
                }
            }
            TrayIconStyle::Sparkline => {
                self.painter
                    .draw_line(r.x + 4.5, r.y + 18.0, r.x + 9.5, r.y + 12.0, 1.6, &dark);
                self.painter
                    .draw_line(r.x + 9.5, r.y + 12.0, r.x + 14.5, r.y + 15.5, 1.6, &dark);
                self.painter
                    .draw_line(r.x + 14.5, r.y + 15.5, r.x + 21.0, r.y + 8.0, 1.6, &dark);
            }
            TrayIconStyle::Bar => {
                self.painter.fill_rounded_rect(
                    Rect::new(r.x + 6.5, r.y + 11.0, 5.0, 10.0),
                    1.5,
                    &dark,
                );
                self.painter.fill_rounded_rect(
                    Rect::new(r.x + 14.5, r.y + 7.0, 5.0, 14.0),
                    1.5,
                    &muted,
                );
            }
            TrayIconStyle::Number => {
                self.painter
                    .draw_text("23", r, FontStyle::SmallMono, TextAlign::Center, &white);
            }
        }
    }

    // =========================================================================
    // Page 3: 监控与自动化 (Screenshots 8 & 9)
    // =========================================================================

    fn draw_monitoring_page(&mut self, page: &mut Rect) {
        self.draw_monitoring_presets(page);
        self.draw_monitoring_sampling_card(page);
        self.draw_monitoring_fullscreen_card(page);
        self.draw_watchdog_rules_card(page);
        if self.leak_detection_enabled && !self.leak_ignored_processes.is_empty() {
            self.draw_ignored_process_settings(page);
        }
    }

    fn draw_monitoring_presets(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_presets, Some(ss.group_presets_hint));
        let t = self.theme;
        let cols = if page.w >= 540.0 { 3 } else { 1 };
        let gap = 10.0;
        let card_w = if cols == 3 {
            ((page.w - gap * 2.0) / 3.0).floor()
        } else {
            page.w
        };
        let card_h = 84.0;
        let active_preset = if self.sample_interval_ms == 500 && self.cpu_alert_threshold == 70 {
            Some(1u8)
        } else if self.sample_interval_ms == 2000 && !self.leak_detection_enabled {
            Some(2u8)
        } else if self.sample_interval_ms == 1000 && self.cpu_alert_threshold == 85 {
            Some(0u8)
        } else {
            None
        };
        let presets = [
            (0u8, ss.preset_balanced_title, ss.preset_balanced_desc),
            (1u8, ss.preset_dev_title, ss.preset_dev_desc),
            (2u8, ss.preset_game_title, ss.preset_game_desc),
        ];

        for (i, (id, title, desc)) in presets.iter().enumerate() {
            let cx = if cols == 3 {
                page.x + i as f32 * (card_w + gap)
            } else {
                page.x
            };
            let cy = if cols == 3 {
                page.y
            } else {
                page.y + i as f32 * (card_h + 8.0)
            };
            let cr = Rect::new(cx, cy, card_w, card_h);
            let selected = active_preset == Some(*id);
            let hovered =
                !self.any_overlay_open() && cr.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.fill_rounded_rect(cr, CARD_RADIUS, &t.panel);
            self.painter.stroke_rounded_rect(
                cr,
                CARD_RADIUS,
                if selected { 1.6 } else { 1.0 },
                if selected {
                    &t.ink
                } else if hovered {
                    &t.border_strong
                } else {
                    &t.border
                },
            );
            #[cfg(test)]
            self.settings_row_bounds.borrow_mut().push(cr);

            self.draw_preset_icon(cr.x + 14.0, cr.y + 17.0, *id, &t.text_1);
            self.painter.draw_text(
                title,
                Rect::new(cr.x + 33.0, cr.y + 14.0, cr.w - 54.0, 20.0),
                FontStyle::BodyMedium,
                TextAlign::Left,
                &t.text_1,
            );
            self.painter.draw_text(
                desc,
                Rect::new(cr.x + 14.0, cr.y + 38.0, cr.w - 28.0, 34.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
            if selected {
                self.draw_checkmark(cr.x + cr.w - 18.0, cr.y + 24.0, &t.ink);
            }
            self.push_hit(cr, UiAction::ApplyMonitorPreset(*id));
        }

        page.y += if cols == 3 {
            card_h + GROUP_GAP
        } else {
            3.0 * card_h + 16.0 + GROUP_GAP
        };
    }

    fn draw_preset_icon(&self, x: f32, y: f32, preset_id: u8, color: &D2D1_COLOR_F) {
        match preset_id {
            0 => {
                // Lightning bolt (平衡办公)
                self.painter
                    .draw_line(x + 8.0, y + 1.0, x + 3.0, y + 7.5, 1.35, color);
                self.painter
                    .draw_line(x + 3.0, y + 7.5, x + 7.5, y + 7.5, 1.35, color);
                self.painter
                    .draw_line(x + 7.5, y + 7.5, x + 5.0, y + 13.5, 1.35, color);
                self.painter
                    .draw_line(x + 5.0, y + 13.5, x + 11.0, y + 6.5, 1.35, color);
                self.painter
                    .draw_line(x + 11.0, y + 6.5, x + 6.8, y + 6.5, 1.35, color);
            }
            1 => {
                // Terminal prompt >_ (开发者深度监控)
                self.painter
                    .draw_line(x + 2.0, y + 3.5, x + 6.0, y + 7.0, 1.4, color);
                self.painter
                    .draw_line(x + 6.0, y + 7.0, x + 2.0, y + 10.5, 1.4, color);
                self.painter
                    .draw_line(x + 7.5, y + 11.0, x + 12.5, y + 11.0, 1.4, color);
            }
            _ => {
                // Gamepad (游戏免打扰)
                self.painter.stroke_rounded_rect(
                    Rect::new(x + 1.0, y + 3.0, 12.0, 8.0),
                    3.0,
                    1.25,
                    color,
                );
                // D-pad on left
                self.painter
                    .draw_line(x + 3.5, y + 7.0, x + 6.5, y + 7.0, 1.2, color);
                self.painter
                    .draw_line(x + 5.0, y + 5.5, x + 5.0, y + 8.5, 1.2, color);
                // Action buttons on right
                self.painter.fill_circle(x + 9.2, y + 6.2, 0.9, color);
                self.painter.fill_circle(x + 10.8, y + 7.8, 0.9, color);
            }
        }
    }

    fn draw_monitoring_sampling_card(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_sampling, None);
        let h1 = Self::grouped_row_height(page.w, 192.0);
        let h2 = Self::grouped_row_height(page.w, 34.0);
        let h3 = Self::grouped_row_height(page.w, 34.0);
        let h4 = Self::grouped_row_height(page.w, 174.0);
        let h5 = Self::grouped_row_height(page.w, 174.0);
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, h1 + h2 + h3 + h4 + h5);

        let mut ry = card.y;
        let c1 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h1,
            false,
            ss.row_interval_title,
            ss.row_interval_desc,
            (192.0, 30.0),
        );
        self.draw_segmented_control(
            c1,
            &[
                (
                    ss.interval_05s,
                    self.sample_interval_ms == 500,
                    UiAction::SetSampleInterval(500),
                ),
                (
                    ss.interval_10s,
                    self.sample_interval_ms == 1000,
                    UiAction::SetSampleInterval(1000),
                ),
                (
                    ss.interval_20s,
                    self.sample_interval_ms == 2000,
                    UiAction::SetSampleInterval(2000),
                ),
            ],
        );
        ry += h1;

        let c2 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h2,
            true,
            ss.row_cpu_utility_title,
            ss.row_cpu_utility_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(c2, self.cpu_use_utility, UiAction::ToggleCpuUseUtility);
        ry += h2;

        let c3 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h3,
            true,
            ss.row_leak_title,
            ss.row_leak_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c3,
            self.leak_detection_enabled,
            UiAction::ToggleLeakDetection,
        );
        ry += h3;

        let c4 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h4,
            true,
            ss.row_cpu_alert_title,
            ss.row_cpu_alert_desc,
            (174.0, 30.0),
        );
        self.draw_segmented_control(
            c4,
            &[
                (
                    "70%",
                    self.cpu_alert_threshold == 70,
                    UiAction::SetCpuAlertThreshold(70),
                ),
                (
                    "85%",
                    self.cpu_alert_threshold == 85,
                    UiAction::SetCpuAlertThreshold(85),
                ),
                (
                    "95%",
                    self.cpu_alert_threshold == 95,
                    UiAction::SetCpuAlertThreshold(95),
                ),
            ],
        );
        ry += h4;

        let c5 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h5,
            true,
            ss.row_mem_alert_title,
            ss.row_mem_alert_desc,
            (174.0, 30.0),
        );
        self.draw_segmented_control(
            c5,
            &[
                (
                    "75%",
                    self.mem_alert_threshold == 75,
                    UiAction::SetMemAlertThreshold(75),
                ),
                (
                    "85%",
                    self.mem_alert_threshold == 85,
                    UiAction::SetMemAlertThreshold(85),
                ),
                (
                    "90%",
                    self.mem_alert_threshold == 90,
                    UiAction::SetMemAlertThreshold(90),
                ),
            ],
        );

        page.y += h1 + h2 + h3 + h4 + h5 + GROUP_GAP;
    }

    fn draw_monitoring_fullscreen_card(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_fullscreen, Some(ss.group_fullscreen_hint));
        let h1 = Self::grouped_row_height(page.w, 34.0);
        let h2 = Self::grouped_row_height(page.w, 34.0);
        let h3 = Self::grouped_row_height(page.w, 34.0);
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, h1 + h2 + h3);

        let mut ry = card.y;
        let c1 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h1,
            false,
            ss.row_fs_hide_pill_title,
            ss.row_fs_hide_pill_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c1,
            self.floating_pill_auto_hide_fullscreen,
            UiAction::ToggleFloatingPillAutoHide,
        );
        ry += h1;

        let c2 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h2,
            true,
            ss.row_fs_throttle_title,
            ss.row_fs_throttle_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c2,
            self.fullscreen_throttle_sampling,
            UiAction::ToggleFullscreenThrottleSampling,
        );
        ry += h2;

        let c3 = self.draw_grouped_row(
            card.x,
            ry,
            card.w,
            h3,
            true,
            ss.row_fs_silence_title,
            ss.row_fs_silence_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c3,
            self.fullscreen_silence_alerts,
            UiAction::ToggleFullscreenSilenceAlerts,
        );

        page.y += h1 + h2 + h3 + GROUP_GAP;
    }

    #[inline(never)]
    fn draw_watchdog_rules_card(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        let t = self.theme;
        let active_count = self.rules.iter().filter(|r| r.enabled).count();
        let mut hint_buf = std::mem::take(&mut self.label_buf);
        hint_buf.clear();
        let _ = write!(&mut hint_buf, "{active_count}{}", ss.watchdog_active_suffix);
        self.draw_group_header(page, ss.group_watchdog, Some(&hint_buf));
        self.label_buf = hint_buf;

        let (px, y, pw) = (page.x, page.y, page.w);
        let body = self.list_scroll.viewport;
        let row_h = if pw < 540.0 { 66.0 } else { 48.0 };
        let rule_rows_h = (self.rules.len() as f32 * row_h).max(row_h);
        let add_bar_stacked = pw < 480.0;
        let memory_rule = self.rule_action_idx % 3 == 2;
        let base_bar_h = if add_bar_stacked { 92.0 } else { 58.0 };
        let add_bar_h = base_bar_h + if memory_rule { 44.0 } else { 0.0 };
        let card_h = add_bar_h + rule_rows_h;
        self.draw_grouped_card_shell(px, y, pw, card_h);

        let add_bar = Rect::new(px, y, pw, add_bar_h);
        let act_w = 164.0;
        let add_w = 96.0;
        let inp_r = if add_bar_stacked {
            Rect::new(
                add_bar.x + ROW_PAD_X,
                add_bar.y + 12.0,
                pw - ROW_PAD_X * 2.0,
                30.0,
            )
        } else {
            Rect::new(
                add_bar.x + ROW_PAD_X,
                add_bar.y + 14.0,
                (pw - ROW_PAD_X * 2.0 - act_w - add_w - 16.0).max(80.0),
                30.0,
            )
        };
        let rule_focused = self.is_input_focused(FocusedInput::RuleInput);
        let rule_txt = std::mem::take(&mut self.rule_input);
        self.draw_text_input(TextInputSpec {
            rect: inp_r,
            text: &rule_txt,
            placeholder: ss.rule_proc_placeholder,
            font: FontStyle::SmallMono,
            radius: 7.0,
            bg: t.subtle,
            border: if rule_focused { t.ink } else { t.border },
            pad_left: 10.0,
            pad_right: 10.0,
            focused: rule_focused,
            alpha: 1.0,
            focus_action: Some(UiAction::FocusRuleInput),
            clear_action: None,
        });
        self.rule_input = rule_txt;

        let act_label = match self.rule_action_idx % 3 {
            0 => ss.rule_action_eco,
            1 => ss.rule_action_below,
            _ => ss.rule_action_mem_alert,
        };
        let (act_btn, add_btn) = if add_bar_stacked {
            let ab = Rect::new(add_bar.x + ROW_PAD_X, add_bar.y + 50.0, act_w, 30.0);
            let db = Rect::new(
                add_bar.x + pw - ROW_PAD_X - add_w,
                add_bar.y + 50.0,
                add_w,
                30.0,
            );
            (ab, db)
        } else {
            let ab = Rect::new(inp_r.x + inp_r.w + 8.0, add_bar.y + 14.0, act_w, 30.0);
            let db = Rect::new(ab.x + ab.w + 8.0, add_bar.y + 14.0, add_w, 30.0);
            (ab, db)
        };
        let act_hov =
            !self.any_overlay_open() && act_btn.contains(self.hover_pos.0, self.hover_pos.1);
        self.painter.fill_rounded_rect(
            act_btn,
            7.0,
            if act_hov { &t.nav_active } else { &t.panel },
        );
        self.painter.stroke_rounded_rect(
            act_btn,
            7.0,
            1.0,
            if act_hov { &t.border_strong } else { &t.border },
        );
        self.painter.draw_text(
            act_label,
            Rect::new(act_btn.x + 10.0, act_btn.y, act_btn.w - 28.0, act_btn.h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_1,
        );
        // Downward dropdown chevron
        let chx = act_btn.x + act_btn.w - 14.0;
        let chy = act_btn.y + act_btn.h * 0.5 - 1.5;
        self.painter
            .draw_line(chx - 3.5, chy, chx, chy + 3.5, 1.3, &t.text_3);
        self.painter
            .draw_line(chx, chy + 3.5, chx + 3.5, chy, 1.3, &t.text_3);
        self.push_hit(act_btn, UiAction::CycleRuleAction);
        // Solid dark "+ Add rule" button
        self.painter.fill_rounded_rect(add_btn, 7.0, &t.ink);
        self.painter.draw_text(
            ss.btn_add_rule,
            add_btn,
            FontStyle::Small,
            TextAlign::Center,
            &t.panel,
        );
        self.push_hit(add_btn, UiAction::AddRule);

        if memory_rule {
            let input_w = (pw - 160.0).min(160.0);
            let input = Rect::new(px + pw - ROW_PAD_X - input_w, y + base_bar_h, input_w, 30.0);
            let focused = self.is_input_focused(FocusedInput::RuleMemory);
            self.painter.draw_text(
                ss.rule_mem_threshold_label,
                Rect::new(px + ROW_PAD_X, input.y, 136.0, 30.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );
            let rule_mem_txt = std::mem::take(&mut self.rule_memory_input);
            self.draw_text_input(TextInputSpec {
                rect: input,
                text: &rule_mem_txt,
                placeholder: ss.rule_mem_placeholder,
                font: FontStyle::SmallMono,
                radius: 7.0,
                bg: t.subtle,
                border: if focused { t.ink } else { t.border },
                pad_left: 10.0,
                pad_right: 10.0,
                focused,
                alpha: 1.0,
                focus_action: Some(UiAction::FocusRuleMemory),
                clear_action: None,
            });
            self.rule_memory_input = rule_mem_txt;
        }

        self.painter.draw_line(
            px,
            y + add_bar_h + 0.5,
            px + pw,
            y + add_bar_h + 0.5,
            1.0,
            &t.border,
        );

        let mut label_buf = std::mem::take(&mut self.label_buf);
        let mut ry = y + add_bar_h;
        if self.rules.is_empty() {
            widgets::draw_empty_state(
                &self.painter,
                &t,
                Rect::new(px, ry, pw, row_h),
                ss.watchdog_empty,
                None,
                None,
            );
        } else {
            let rules = std::mem::take(&mut self.rules);
            let rows_y = ry;
            let first = ((body.y - rows_y) / row_h).floor().max(0.0) as usize;
            let count = (body.h / row_h).ceil().max(0.0) as usize + 2;
            for (idx, rule) in rules.iter().enumerate().skip(first).take(count) {
                ry = rows_y + idx as f32 * row_h;
                if ry + row_h >= body.y && ry <= body.y + body.h {
                    if idx > 0 {
                        self.painter.draw_line(
                            px + ROW_PAD_X,
                            ry + 0.5,
                            px + pw - ROW_PAD_X,
                            ry + 0.5,
                            1.0,
                            &t.border,
                        );
                    }
                    self.painter.draw_text(
                        &rule.process_pattern,
                        Rect::new(
                            px + ROW_PAD_X,
                            ry,
                            if pw < 540.0 { pw - 116.0 } else { 190.0 },
                            if pw < 540.0 { 32.0 } else { row_h },
                        ),
                        FontStyle::Mono,
                        TextAlign::Left,
                        &t.text_1,
                    );
                    match rule.action {
                        RuleAction::EcoQoS(on) => {
                            label_buf.clear();
                            label_buf.push_str(if on { ss.rule_eco_on } else { ss.rule_eco_off });
                        }
                        action => action.write_label(&mut label_buf),
                    }
                    self.painter.draw_text(
                        &label_buf,
                        if pw < 540.0 {
                            Rect::new(px + ROW_PAD_X, ry + 30.0, pw - 116.0, 30.0)
                        } else {
                            Rect::new(px + 210.0, ry, pw - 310.0, row_h)
                        },
                        FontStyle::Small,
                        TextAlign::Left,
                        &t.text_2,
                    );
                    self.draw_pill_switch(
                        Rect::new(px + pw - 86.0, ry + (row_h - 18.0) * 0.5, 32.0, 18.0),
                        rule.enabled,
                        UiAction::ToggleRule(idx),
                    );
                    let del_r = Rect::new(px + pw - 44.0, ry + (row_h - 28.0) * 0.5, 28.0, 28.0);
                    let del_hov = !self.any_overlay_open()
                        && del_r.contains(self.hover_pos.0, self.hover_pos.1);
                    if del_hov {
                        self.painter
                            .fill_rounded_rect(del_r, 6.0, &rgba(0xEF, 0x44, 0x44, 0.12));
                    }
                    self.draw_trash_icon(del_r, if del_hov { &t.danger } else { &t.text_3 });
                    self.push_hit(del_r, UiAction::DeleteRule(idx));
                }
            }
            self.rules = rules;
        }
        self.label_buf = label_buf;
        page.y += card_h + GROUP_GAP;
    }

    #[inline(never)]
    fn draw_ignored_process_settings(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_ignored, None);
        let t = self.theme;
        let row_h = 44.0;
        let hdr_h = 46.0;
        let card_h = hdr_h + self.leak_ignored_processes.len() as f32 * row_h;
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, card_h);

        self.painter.draw_text(
            ss.ignored_desc,
            Rect::new(card.x + ROW_PAD_X, card.y, card.w - 130.0, hdr_h),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );
        self.draw_outline_btn(
            Rect::new(card.x + card.w - ROW_PAD_X - 88.0, card.y + 9.0, 88.0, 28.0),
            ss.btn_restore_all,
            false,
            false,
            UiAction::RestoreAllLeakIgnored,
        );

        let body = self.list_scroll.viewport;
        let ignored = std::mem::take(&mut self.leak_ignored_processes);
        let rows_y = card.y + hdr_h;
        let first = ((body.y - rows_y) / row_h).floor().max(0.0) as usize;
        let count = (body.h / row_h).ceil().max(0.0) as usize + 2;
        for (idx, name) in ignored.iter().enumerate().skip(first).take(count) {
            let ry = rows_y + idx as f32 * row_h;
            if ry + row_h >= body.y && ry <= body.y + body.h {
                self.painter.draw_line(
                    card.x + ROW_PAD_X,
                    ry + 0.5,
                    card.x + card.w - ROW_PAD_X,
                    ry + 0.5,
                    1.0,
                    &t.border,
                );
                self.painter.draw_text(
                    name,
                    Rect::new(card.x + ROW_PAD_X, ry, card.w - 110.0, row_h),
                    FontStyle::Mono,
                    TextAlign::Left,
                    &t.text_1,
                );
                self.draw_outline_btn(
                    Rect::new(card.x + card.w - ROW_PAD_X - 64.0, ry + 8.0, 64.0, 28.0),
                    ss.btn_restore,
                    false,
                    false,
                    UiAction::RestoreLeakIgnored(idx),
                );
            }
        }
        self.leak_ignored_processes = ignored;
        page.y += card_h + GROUP_GAP;
    }

    // =========================================================================
    // Page 4: 快捷键与交互 (Screenshot 10)
    // =========================================================================

    fn draw_hotkeys_interaction_page(&mut self, page: &mut Rect) {
        let ss = &velt_core::i18n::strings().ui_settings;
        self.draw_group_header(page, ss.group_hotkeys, Some(ss.group_hotkeys_hint));
        let ctrl_w = 212.0;
        let h_row = Self::grouped_row_height(page.w, ctrl_w);
        let card = self.draw_grouped_card_shell(page.x, page.y, page.w, h_row * 4.0);

        let slots = [
            (
                0u8,
                ss.hk_toggle_win_title,
                ss.hk_toggle_win_desc,
                self.toggle_window_hotkey,
            ),
            (
                1u8,
                ss.hk_toggle_pill_title,
                ss.hk_toggle_pill_desc,
                self.toggle_pill_hotkey,
            ),
            (
                2u8,
                ss.hk_clean_mem_title,
                ss.hk_clean_mem_desc,
                self.memory_clean_hotkey,
            ),
            (
                3u8,
                ss.hk_hunter_title,
                ss.hk_hunter_desc,
                self.hunter_hotkey,
            ),
        ];

        for (i, (slot, title, desc, hotkey)) in slots.iter().enumerate() {
            let ry = card.y + i as f32 * h_row;
            let ctrl = self.draw_grouped_row(
                card.x,
                ry,
                card.w,
                h_row,
                i > 0,
                title,
                desc,
                (ctrl_w, 30.0),
            );
            let recording = self.hotkey_recording && self.hotkey_recording_slot == Some(*slot);
            let key_w = (ctrl.w - 58.0).max(90.0);
            let key_r = Rect::new(ctrl.x, ctrl.y, key_w, 30.0);
            let clr_r = Rect::new(key_r.x + key_r.w + 8.0, ctrl.y, 50.0, 30.0);

            let mut buf = std::mem::take(&mut self.label_buf);
            buf.clear();
            if recording {
                buf.push_str(ss.hk_recording);
            } else if let Some(hk) = hotkey {
                let _ = write!(&mut buf, "{hk}");
            } else {
                buf.push_str(ss.hk_unset);
            }
            let t = self.theme;
            self.painter.fill_rounded_rect(
                key_r,
                7.0,
                if recording { &t.accent_soft } else { &t.subtle },
            );
            self.painter.stroke_rounded_rect(
                key_r,
                7.0,
                if recording { 1.4 } else { 1.0 },
                if recording { &t.accent } else { &t.border },
            );
            self.painter.draw_text(
                &buf,
                key_r,
                FontStyle::SmallMono,
                TextAlign::Center,
                if recording {
                    &t.accent
                } else if hotkey.is_some() {
                    &t.text_1
                } else {
                    &t.text_3
                },
            );
            self.label_buf = buf;
            self.push_hit(key_r, UiAction::RecordGlobalHotkey(*slot));
            self.draw_outline_btn(
                clr_r,
                ss.btn_clear,
                false,
                false,
                UiAction::ClearGlobalHotkey(*slot),
            );
        }
        page.y += h_row * 4.0 + GROUP_GAP;

        // Main window & table interaction card
        self.draw_group_header(page, ss.group_window_behavior, None);
        let i1 = Self::grouped_row_height(page.w, 136.0);
        let i2 = Self::grouped_row_height(page.w, 212.0);
        let i3 = Self::grouped_row_height(page.w, 34.0);
        let i4 = Self::grouped_row_height(page.w, 34.0);
        let card2 = self.draw_grouped_card_shell(page.x, page.y, page.w, i1 + i2 + i3 + i4);

        let mut ry = card2.y;
        let c1 = self.draw_grouped_row(
            card2.x,
            ry,
            card2.w,
            i1,
            false,
            ss.row_default_tab_title,
            ss.row_default_tab_desc,
            (136.0, 30.0),
        );
        let tab_label = match self.default_tab {
            0 => ss.default_tab_proc,
            1 => ss.default_tab_perf,
            2 => ss.default_tab_hist,
            3 => ss.default_tab_net,
            4 => ss.default_tab_svc,
            5 => ss.default_tab_startup,
            6 => ss.default_tab_mem,
            _ => ss.default_tab_users,
        };
        self.draw_outline_btn(c1, tab_label, false, false, UiAction::CycleDefaultTab);
        ry += i1;

        let c2 = self.draw_grouped_row(
            card2.x,
            ry,
            card2.w,
            i2,
            true,
            ss.row_close_behavior_title,
            ss.row_close_behavior_desc,
            (212.0, 30.0),
        );
        self.draw_segmented_control(
            c2,
            &[
                (
                    ss.close_tray,
                    self.close_behavior == CloseBehavior::MinimizeToTray,
                    UiAction::SetCloseBehavior(CloseBehavior::MinimizeToTray),
                ),
                (
                    ss.close_exit,
                    self.close_behavior == CloseBehavior::Exit,
                    UiAction::SetCloseBehavior(CloseBehavior::Exit),
                ),
                (
                    ss.close_ask,
                    self.close_behavior == CloseBehavior::Ask,
                    UiAction::SetCloseBehavior(CloseBehavior::Ask),
                ),
            ],
        );
        ry += i2;

        let c3 = self.draw_grouped_row(
            card2.x,
            ry,
            card2.w,
            i3,
            true,
            ss.row_always_on_top_title,
            ss.row_always_on_top_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(c3, self.always_on_top, UiAction::ToggleAlwaysOnTop);
        ry += i3;

        let c4 = self.draw_grouped_row(
            card2.x,
            ry,
            card2.w,
            i4,
            true,
            ss.row_hover_pause_title,
            ss.row_hover_pause_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(c4, self.hover_pause_sort, UiAction::ToggleHoverPauseSort);

        page.y += i1 + i2 + i3 + i4 + GROUP_GAP;
    }

    // =========================================================================
    // Page 5: 系统与配置 (Screenshot 11)
    // =========================================================================

    fn permission_available(&self, action: &UiAction) -> bool {
        let min_height = match action {
            UiAction::RequestElevation if !self.is_elevated => 29.5,
            UiAction::SetDefaultRunAsAdmin(_) => 24.5,
            _ => return false,
        };
        self.active_tab == ActiveTab::Settings
            && !self.any_overlay_open()
            && !self.update_popup_visible
            && !self.col_menu_open
            && !self.any_input_focused()
            && self
                .hit_regions
                .iter()
                .any(|h| h.action == *action && h.rect.h >= min_height)
    }

    pub fn clear_permission_focus(&mut self) {
        self.permission_focus = None;
    }

    /// Moving focus never changes the saved policy or starts a process.
    pub fn permission_key(&mut self, vk: u16) -> Option<UiAction> {
        let controls = [
            UiAction::RequestElevation,
            UiAction::SetDefaultRunAsAdmin(false),
            UiAction::SetDefaultRunAsAdmin(true),
        ];
        let current = self
            .permission_focus
            .take()
            .filter(|a| self.permission_available(a));
        if vk == 9 {
            let next = current
                .as_ref()
                .and_then(|a| controls.iter().position(|c| a == c))
                .map_or(0, |i| i + 1);
            self.permission_focus = controls
                .into_iter()
                .skip(next)
                .find(|a| self.permission_available(a));
            return (current.is_some() || self.permission_focus.is_some())
                .then_some(UiAction::None);
        }
        let current = current?;
        match vk {
            27 => {}
            13 | 32 => return Some(current),
            37 | 39 if matches!(current, UiAction::SetDefaultRunAsAdmin(_)) => {
                let next = UiAction::SetDefaultRunAsAdmin(vk == 39);
                self.permission_focus = Some(if self.permission_available(&next) {
                    next
                } else {
                    current
                });
            }
            _ => {
                self.permission_focus = Some(current);
                return None;
            }
        }
        Some(UiAction::None)
    }

    fn draw_system_config_page(&mut self, page: &mut Rect, _state: &AppState) {
        let i18n = velt_core::i18n::strings();
        let ss = &i18n.ui_settings;
        let t = self.theme;
        // The current token and the persistent launch policy are independent.
        self.draw_group_header(page, ss.group_system_integration, None);
        let action_width = if self.is_elevated { 0.0 } else { 196.0 };
        let permission_h = Self::grouped_row_height(page.w, action_width);
        let default_h = Self::grouped_row_height(page.w, 196.0);
        let h1 = Self::grouped_row_height(page.w, 292.0);
        let h2 = Self::grouped_row_height(page.w, 34.0);
        let h3 = Self::grouped_row_height(page.w, 34.0);
        let card1 = self.draw_grouped_card_shell(
            page.x,
            page.y,
            page.w,
            permission_h + default_h + h1 + h2 + h3,
        );

        let mut ry = card1.y;
        let control = self.draw_grouped_row(
            card1.x,
            ry,
            card1.w,
            permission_h,
            false,
            ss.row_perm_title,
            if self.is_elevated {
                ss.perm_current_admin
            } else {
                ss.perm_current_standard
            },
            (action_width, 30.0),
        );
        let status_w = if permission_h > 62.0 || self.is_elevated {
            card1.w - ROW_PAD_X * 2.0
        } else {
            control.x - card1.x - ROW_PAD_X - 16.0
        };
        self.permission_status_rect = Rect::new(card1.x + ROW_PAD_X, ry + 10.0, status_w, 40.0)
            .intersect(self.list_scroll.viewport);
        if !self.is_elevated {
            self.draw_outline_btn(
                control,
                elevate_label(),
                false,
                false,
                UiAction::RequestElevation,
            );
            if self.permission_focus == Some(UiAction::RequestElevation) && !self.any_overlay_open()
            {
                self.painter.stroke_rounded_rect(
                    Rect::new(
                        control.x - 3.0,
                        control.y - 3.0,
                        control.w + 6.0,
                        control.h + 6.0,
                    ),
                    8.0,
                    2.0,
                    &t.focus,
                );
            }
        }
        ry += permission_h;
        let default_control = self.draw_grouped_row(
            card1.x,
            ry,
            card1.w,
            default_h,
            true,
            if self.default_permission_pending {
                ss.row_default_perm_unsaved
            } else {
                ss.row_default_perm_title
            },
            ss.row_default_perm_desc,
            (196.0, 30.0),
        );
        self.draw_segmented_control(
            default_control,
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
        ry += default_h;
        let auto_strategy = if matches!(self.elevated_autostart, AutostartState::Enabled) {
            2u8
        } else if matches!(self.launch_at_startup, AutostartState::Enabled) {
            1u8
        } else {
            0u8
        };
        let auto_desc = match &self.elevated_autostart {
            AutostartState::Foreign => ss.autostart_foreign,
            AutostartState::InvalidConfiguration => ss.autostart_invalid,
            _ => ss.autostart_desc,
        };
        let c1 = self.draw_grouped_row(
            card1.x,
            ry,
            card1.w,
            h1,
            true,
            ss.row_autostart_title,
            auto_desc,
            (292.0, 30.0),
        );
        self.draw_segmented_control(
            c1,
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
        ry += h1;

        let c2 = self.draw_grouped_row(
            card1.x,
            ry,
            card1.w,
            h2,
            true,
            ss.row_ifeo_title,
            ss.row_ifeo_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(c2, self.ifeo_enabled, UiAction::ToggleIfeo);
        ry += h2;

        let c3 = self.draw_grouped_row(
            card1.x,
            ry,
            card1.w,
            h3,
            true,
            ss.row_hw_accel_title,
            ss.row_hw_accel_desc,
            (32.0, 18.0),
        );
        self.draw_pill_switch(
            c3,
            self.painter.render_preference() == RenderPreference::Auto,
            UiAction::ToggleHardwareAcceleration,
        );
        page.y += permission_h + default_h + h1 + h2 + h3 + GROUP_GAP;

        // Group 2: Backup, migration & reset
        self.draw_group_header(page, ss.group_backup, None);
        let b1 = Self::grouped_row_height(page.w, 212.0);
        let b_ob_w = 164.0;
        let b_ob = Self::grouped_row_height(page.w, b_ob_w);
        let b2 = Self::grouped_row_height(page.w, 112.0);
        let card2 = self.draw_grouped_card_shell(page.x, page.y, page.w, b1 + b_ob + b2);

        let mut ry2 = card2.y;
        let bc1 = self.draw_grouped_row(
            card2.x,
            ry2,
            card2.w,
            b1,
            false,
            ss.row_export_import_title,
            ss.row_export_import_desc,
            (212.0, 30.0),
        );
        self.draw_system_icon_btn(
            Rect::new(bc1.x, bc1.y, 102.0, 30.0),
            ss.btn_export_json,
            0,
            false,
            UiAction::ExportSettingsJson,
        );
        self.draw_system_icon_btn(
            Rect::new(bc1.x + 110.0, bc1.y, 102.0, 30.0),
            ss.btn_import_json,
            1,
            false,
            UiAction::ImportSettingsJson,
        );
        ry2 += b1;

        let bc_ob = self.draw_grouped_row(
            card2.x,
            ry2,
            card2.w,
            b_ob,
            true,
            i18n.onboarding.settings_rerun_title,
            i18n.onboarding.settings_rerun_desc,
            (b_ob_w, 30.0),
        );
        self.draw_outline_btn(
            bc_ob,
            i18n.onboarding.settings_rerun_btn,
            false,
            false,
            UiAction::OpenOnboarding,
        );
        ry2 += b_ob;

        let bc2 = self.draw_grouped_row(
            card2.x,
            ry2,
            card2.w,
            b2,
            true,
            ss.row_reset_title,
            ss.row_reset_desc,
            (112.0, 30.0),
        );
        self.draw_system_icon_btn(
            bc2,
            i18n.ui_modals.btn_reset_default,
            2,
            true,
            UiAction::ResetSettingsDefault,
        );
        page.y += b1 + b_ob + b2 + GROUP_GAP;

        // Group 3: Version & Update Center
        let mut fmt_buf = std::mem::take(&mut self.fmt_buf);
        fmt_buf.clear();
        let last_check_hint = if let Some(ts) = self.last_update_check {
            fmt_buf.push_str(ss.last_check_prefix);
            let mut hms_buf = std::mem::take(&mut self.label_buf);
            let hms = velt_core::format_unix_local_hms_into(&mut hms_buf, ts);
            fmt_buf.push_str(hms);
            self.label_buf = hms_buf;
            fmt_buf.as_str()
        } else {
            ss.last_check_never
        };
        self.draw_group_header(page, ss.group_updates, Some(last_check_hint));
        self.fmt_buf = fmt_buf;

        let is_avail = matches!(self.update_status, UpdateStatus::Available { .. });
        let hero_h = 74.0_f32;
        let detail_h = if is_avail { 76.0_f32 } else { 0.0_f32 };
        let u1 = Self::grouped_row_height(page.w, 282.0);
        let card3 = self.draw_grouped_card_shell(page.x, page.y, page.w, hero_h + detail_h + u1);

        // Top section: Velt 4-bar badge + Version/Channel title + Status subtitle + Primary CTA
        #[cfg(test)]
        self.settings_row_bounds
            .borrow_mut()
            .push(Rect::new(card3.x, card3.y, card3.w, hero_h));

        let badge = Rect::new(card3.x + 16.0, card3.y + (hero_h - 40.0) * 0.5, 40.0, 40.0);
        self.draw_velt_four_bar_badge(badge);

        let btn_w = 116.0_f32;
        let btn_h = 32.0_f32;
        let btn_r = Rect::new(
            card3.x + card3.w - 16.0 - btn_w,
            card3.y + (hero_h - btn_h) * 0.5,
            btn_w,
            btn_h,
        );
        let info_x = badge.x + badge.w + 14.0;
        let info_w = (btn_r.x - info_x - 12.0).max(80.0);

        let mut fmt_buf = std::mem::take(&mut self.fmt_buf);
        let mut label_buf = std::mem::take(&mut self.label_buf);
        fmt_buf.clear();
        let channel_label = match &self.update_status {
            UpdateStatus::Available {
                prerelease: Some(true),
                ..
            } => ss.channel_beta,
            _ => ss.channel_stable,
        };
        let _ = write!(
            &mut fmt_buf,
            "Velt v{} · {channel_label}",
            env!("CARGO_PKG_VERSION")
        );
        self.painter.draw_text(
            &fmt_buf,
            Rect::new(info_x, card3.y + 16.0, info_w, 20.0),
            FontStyle::BodyMedium,
            TextAlign::Left,
            &t.text_1,
        );

        let (sub_color, btn_kind) = match &self.update_status {
            UpdateStatus::Idle => {
                label_buf.clear();
                label_buf.push_str(ss.update_idle_desc);
                (t.text_2, 0u8)
            }
            UpdateStatus::Checking => {
                label_buf.clear();
                label_buf.push_str(ss.update_checking_desc);
                (t.text_2, 1u8)
            }
            UpdateStatus::UpToDate { .. } => {
                label_buf.clear();
                label_buf.push_str(ss.update_up_to_date_desc);
                (t.text_2, 0u8)
            }
            UpdateStatus::Available {
                latest_tag,
                download_url,
                sha256sums_url,
                asset_size_bytes,
                published_at,
                ..
            } => {
                label_buf.clear();
                let _ = write!(&mut label_buf, "{}{latest_tag}", ss.update_found_prefix);
                let date_str = published_at
                    .as_deref()
                    .and_then(|s| s.get(..10))
                    .filter(|d| {
                        d.as_bytes().get(4) == Some(&b'-') && d.as_bytes().get(7) == Some(&b'-')
                    });
                match (asset_size_bytes, date_str) {
                    (Some(bytes), Some(date)) => {
                        let mb = *bytes as f64 / (1024.0 * 1024.0);
                        let _ = write!(&mut label_buf, " ({mb:.1} MB · {date})");
                    }
                    (Some(bytes), None) => {
                        let mb = *bytes as f64 / (1024.0 * 1024.0);
                        let _ = write!(&mut label_buf, " ({mb:.1} MB)");
                    }
                    (None, Some(date)) => {
                        let _ = write!(&mut label_buf, " ({date})");
                    }
                    (None, None) => {}
                }
                let kind = if download_url.is_some() && sha256sums_url.is_some() {
                    4u8
                } else {
                    5u8
                };
                (t.accent, kind)
            }
            UpdateStatus::Downloading { latest_tag } => {
                label_buf.clear();
                let _ = write!(
                    &mut label_buf,
                    "{}{latest_tag}…",
                    ss.update_downloading_prefix
                );
                (t.accent, 2u8)
            }
            UpdateStatus::ReadyToRestart { latest_tag } => {
                label_buf.clear();
                let _ = write!(
                    &mut label_buf,
                    "{}{latest_tag}{}",
                    ss.update_ready_prefix, ss.update_ready_suffix
                );
                (t.accent, 3u8)
            }
            UpdateStatus::Error(err) => {
                label_buf.clear();
                let _ = write!(&mut label_buf, "{}{err}", ss.update_failed_prefix);
                (t.danger, 0u8)
            }
        };
        self.painter.draw_text(
            &label_buf,
            Rect::new(info_x, card3.y + 39.0, info_w, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &sub_color,
        );

        match btn_kind {
            1 => {
                self.painter.fill_rounded_rect(btn_r, 7.0, &t.subtle);
                self.painter.stroke_rounded_rect(btn_r, 7.0, 1.0, &t.border);
                self.painter.draw_text(
                    ss.btn_checking,
                    btn_r,
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_3,
                );
            }
            2 => {
                self.painter.fill_rounded_rect(btn_r, 7.0, &t.subtle);
                self.painter.stroke_rounded_rect(btn_r, 7.0, 1.0, &t.border);
                self.painter.draw_text(
                    i18n.ui_nav.update_btn_downloading,
                    btn_r,
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.text_3,
                );
            }
            3 => {
                self.painter.fill_rounded_rect(btn_r, 7.0, &t.accent_soft);
                self.painter.draw_text(
                    i18n.ui_nav.update_btn_manual_install,
                    btn_r,
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.accent,
                );
            }
            4 | 5 => {
                let hov =
                    !self.any_overlay_open() && btn_r.contains(self.hover_pos.0, self.hover_pos.1);
                let bg = if hov { fade_color(t.ink, 0.88) } else { t.ink };
                self.painter.fill_rounded_rect(btn_r, 7.0, &bg);
                self.draw_download_icon(btn_r.x + 12.0, btn_r.y + btn_r.h * 0.5, &t.ink_inv);
                let (label, action) = if btn_kind == 4 {
                    (i18n.ui_nav.update_btn_update_now, UiAction::InstallUpdate)
                } else {
                    (
                        i18n.ui_nav.update_btn_release_page,
                        UiAction::OpenReleasePage,
                    )
                };
                self.painter.draw_text(
                    label,
                    Rect::new(btn_r.x + 24.0, btn_r.y, btn_r.w - 30.0, btn_r.h),
                    FontStyle::Small,
                    TextAlign::Center,
                    &t.ink_inv,
                );
                self.push_hit(btn_r, action);
            }
            _ => {
                self.draw_system_icon_btn(
                    btn_r,
                    ss.btn_check_update,
                    3,
                    false,
                    UiAction::CheckForUpdates,
                );
            }
        }

        let mut ry3 = card3.y + hero_h;

        // Expanded lower section when a newer version is available
        if let UpdateStatus::Available {
            latest_tag,
            summary,
            skipped,
            ..
        } = &self.update_status
        {
            let skipped = *skipped;
            self.painter.draw_line(
                card3.x + 16.0,
                ry3 + 0.5,
                card3.x + card3.w - 16.0,
                ry3 + 0.5,
                1.0,
                &t.border,
            );
            fmt_buf.clear();
            let _ = write!(
                &mut fmt_buf,
                "v{} → {latest_tag}",
                env!("CARGO_PKG_VERSION")
            );
            if !summary.trim().is_empty() {
                fmt_buf.push_str(" · ");
                fmt_buf.push_str(summary.trim());
            }
            label_buf.clear();
            if skipped {
                let _ = write!(&mut label_buf, "{}{latest_tag}", ss.skipped_prefix);
            } else {
                let _ = write!(&mut label_buf, "{}{latest_tag}", ss.skip_prefix);
            }
            self.painter.draw_text(
                &fmt_buf,
                Rect::new(card3.x + 16.0, ry3 + 12.0, card3.w - 32.0, 18.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_2,
            );

            // Bottom action row: left [📄 View full changelog], right Skip v0.2.y / Skipped v0.2.y
            let action_y = ry3 + 38.0;
            let log_r = Rect::new(card3.x + 16.0, action_y, 156.0, 28.0);
            let log_hov =
                !self.any_overlay_open() && log_r.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.fill_rounded_rect(
                log_r,
                7.0,
                if log_hov { &t.nav_active } else { &t.panel },
            );
            self.painter.stroke_rounded_rect(
                log_r,
                7.0,
                1.0,
                if log_hov { &t.border_strong } else { &t.border },
            );
            self.draw_doc_icon(log_r.x + 10.0, log_r.y + log_r.h * 0.5, &t.text_2);
            self.painter.draw_text(
                ss.btn_full_changelog,
                Rect::new(log_r.x + 24.0, log_r.y, log_r.w - 30.0, log_r.h),
                FontStyle::Small,
                TextAlign::Center,
                &t.text_1,
            );
            self.push_hit(log_r, UiAction::OpenReleasePage);

            let skip_w = 112.0_f32;
            let skip_r = Rect::new(card3.x + card3.w - 16.0 - skip_w, action_y, skip_w, 28.0);
            let skip_hov = !skipped
                && !self.any_overlay_open()
                && skip_r.contains(self.hover_pos.0, self.hover_pos.1);
            self.painter.draw_text(
                &label_buf,
                skip_r,
                FontStyle::Small,
                TextAlign::Right,
                if skip_hov { &t.text_1 } else { &t.text_3 },
            );
            if !skipped {
                self.push_hit(skip_r, UiAction::SkipUpdateVersion);
            }

            ry3 += detail_h;
        }
        self.fmt_buf = fmt_buf;
        self.label_buf = label_buf;

        // Divider before Update Policy row
        self.painter.draw_line(
            card3.x + 16.0,
            ry3 + 0.5,
            card3.x + card3.w - 16.0,
            ry3 + 0.5,
            1.0,
            &t.border,
        );
        let is_auto = self.auto_update;
        let is_startup = !self.auto_update && self.auto_check_update;
        let is_manual = !self.auto_update && !self.auto_check_update;
        let uc1 = self.draw_grouped_row(
            card3.x,
            ry3,
            card3.w,
            u1,
            true,
            ss.row_update_strategy_title,
            ss.row_update_strategy_desc,
            (282.0, 30.0),
        );
        self.draw_segmented_control(
            uc1,
            &[
                (
                    ss.update_strat_startup,
                    is_startup,
                    UiAction::SetUpdateStrategy(0),
                ),
                (
                    ss.update_strat_auto,
                    is_auto,
                    UiAction::SetUpdateStrategy(1),
                ),
                (
                    ss.update_strat_manual,
                    is_manual,
                    UiAction::SetUpdateStrategy(2),
                ),
            ],
        );
        page.y += hero_h + detail_h + u1 + GROUP_GAP;
    }

    fn draw_system_icon_btn(
        &mut self,
        r: Rect,
        label: &str,
        icon_kind: u8,
        danger: bool,
        action: UiAction,
    ) {
        let t = self.theme;
        let hov = !self.any_overlay_open() && r.contains(self.hover_pos.0, self.hover_pos.1);
        let bg = if danger {
            if hov {
                rgba(0xEF, 0x44, 0x44, 0.12)
            } else {
                t.panel
            }
        } else if hov {
            t.nav_active
        } else {
            t.panel
        };
        let border = if danger {
            t.danger
        } else if hov {
            t.border_strong
        } else {
            t.border
        };
        let fg = if danger { t.danger } else { t.text_1 };
        self.painter.fill_rounded_rect(r, 7.0, &bg);
        self.painter.stroke_rounded_rect(r, 7.0, 1.0, &border);

        let ix = r.x + 11.0;
        let cy = r.y + r.h * 0.5;
        match icon_kind {
            0 => {
                // Download arrow into tray (导出 JSON)
                self.painter
                    .draw_line(ix + 5.0, cy - 4.5, ix + 5.0, cy + 2.0, 1.25, &fg);
                self.painter
                    .draw_line(ix + 2.5, cy - 0.5, ix + 5.0, cy + 2.2, 1.25, &fg);
                self.painter
                    .draw_line(ix + 7.5, cy - 0.5, ix + 5.0, cy + 2.2, 1.25, &fg);
                self.painter
                    .draw_line(ix + 1.5, cy + 4.2, ix + 8.5, cy + 4.2, 1.25, &fg);
            }
            1 => {
                // Upload arrow from tray (导入配置)
                self.painter
                    .draw_line(ix + 5.0, cy + 2.2, ix + 5.0, cy - 4.2, 1.25, &fg);
                self.painter
                    .draw_line(ix + 2.5, cy - 1.5, ix + 5.0, cy - 4.2, 1.25, &fg);
                self.painter
                    .draw_line(ix + 7.5, cy - 1.5, ix + 5.0, cy - 4.2, 1.25, &fg);
                self.painter
                    .draw_line(ix + 1.5, cy + 4.2, ix + 8.5, cy + 4.2, 1.25, &fg);
            }
            2 => {
                // Circular reset arrow (恢复默认)
                self.painter
                    .draw_arc_gauge(ix + 5.2, cy + 0.2, 4.3, 1.25, 100.0, fg, fg);
                self.painter
                    .draw_line(ix + 1.2, cy - 3.6, ix + 1.2, cy - 0.6, 1.25, &fg);
                self.painter
                    .draw_line(ix + 1.2, cy - 0.6, ix + 4.2, cy - 0.6, 1.25, &fg);
            }
            _ => {
                // Sparkle / update star (检查更新)
                self.painter
                    .draw_line(ix + 5.0, cy - 4.5, ix + 5.0, cy + 4.5, 1.2, &fg);
                self.painter.draw_line(ix + 0.8, cy, ix + 9.2, cy, 1.2, &fg);
                self.painter
                    .draw_line(ix + 2.4, cy - 2.6, ix + 7.6, cy + 2.6, 1.0, &fg);
                self.painter
                    .draw_line(ix + 7.6, cy - 2.6, ix + 2.4, cy + 2.6, 1.0, &fg);
            }
        }
        self.painter.draw_text(
            label,
            Rect::new(r.x + 24.0, r.y, r.w - 30.0, r.h),
            FontStyle::Small,
            TextAlign::Center,
            &fg,
        );
        self.push_hit(r, action);
    }

    pub fn rule_memory_threshold(&self) -> Option<u64> {
        self.rule_memory_input
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|mb| *mb > 0 && mb.checked_mul(1024 * 1024).is_some())
    }

    pub fn current_rule_action(&self) -> RuleAction {
        match self.rule_action_idx % 3 {
            0 => RuleAction::EcoQoS(true),
            1 => RuleAction::Priority(PriorityClass::BelowNormal),
            _ => RuleAction::MemoryAlertMb(self.rule_memory_threshold().unwrap_or(0)),
        }
    }
}
