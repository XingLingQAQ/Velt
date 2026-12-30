//! Status notices share the same hit targets and semantics in every appearance.

use crate::painter::{FontStyle, Rect, TextAlign, UiGlyph};
use crate::theme::ThemeStyle;
use crate::ui_util::fade_color;
use crate::{ToastTone, UiAction, VeltUi};

pub(crate) fn draw(ui: &mut VeltUi) {
    let Some(message) = ui.status_toast.as_deref() else {
        return;
    };
    let alpha = ui.toast_alpha.clamp(0.0, 1.0);
    let onboarding_error =
        ui.onboarding_open && ui.has_error_toast() && ui.overlay.details.is_none();
    if alpha <= 0.02
        || ui.close_modal_open
        || (!onboarding_error && (ui.any_overlay_open() || ui.update_popup_visible))
    {
        return;
    }

    let t = ui.theme;
    let color = |c| fade_color(c, alpha);
    let paper = t.style() == ThemeStyle::Paper;
    let font = if paper {
        FontStyle::Small
    } else {
        FontStyle::FluentSmall
    };
    let radius = if ui.is_neutral() { 10.0 } else { 8.0 };
    let error = ui.has_error_toast();
    let details = velt_core::i18n::strings().ui_nav.details_f8;
    let link_w = if ui.toast_target.is_none() {
        ui.painter.measure_text_width(details, font).ceil() + 18.0
    } else {
        0.0
    };
    let close_w = if error { 34.0 } else { 0.0 };
    let text_x = 40.0;
    let padding = text_x + link_w + close_w + 14.0;
    let width = (ui.painter.measure_text_width(message, font).ceil() + padding)
        .clamp(240.0, (ui.width - 32.0).clamp(240.0, 540.0));
    let height = (38.0 * ui.painter.font_scale()).max(42.0).ceil();
    // Keep the setup navigation usable even when an error stays on screen.
    let (x, y) = if onboarding_error {
        ((ui.width - width) * 0.5, 12.0)
    } else {
        (ui.width - width - 16.0, ui.height - height - 16.0)
    };
    let r = Rect::new(x, y, width, height);
    ui.toast_rect = Some(r);

    ui.painter.draw_shadow_rounded_rect(r, radius, 0.6 * alpha);
    ui.painter.fill_rounded_rect(r, radius, &color(t.raised));
    ui.painter
        .stroke_rounded_rect(r, radius, 1.0, &color(t.border));
    let cx = r.x + 22.0;
    let cy = (r.y + r.h * 0.5).round();
    let ink = color(if t.high_contrast {
        t.text_1
    } else {
        match ui.toast_tone {
            ToastTone::Info => t.accent,
            ToastTone::Success => t.success,
            ToastTone::Warning => t.amber,
            ToastTone::Error => t.danger,
        }
    });
    if ui.toast_tone == ToastTone::Warning {
        ui.painter.draw_ui_glyph(
            UiGlyph::Warning,
            Rect::new(cx - 8.0, cy - 8.0, 16.0, 16.0),
            ink,
        );
    } else {
        ui.painter.stroke_circle(cx, cy, 7.0, 1.5, &ink);
        let line = |ax, ay, bx, by| {
            ui.painter
                .draw_line(cx + ax, cy + ay, cx + bx, cy + by, 1.5, &ink)
        };
        match ui.toast_tone {
            ToastTone::Info => {
                ui.painter.fill_circle(cx, cy - 2.8, 0.85, &ink);
                line(0.0, -0.5, 0.0, 3.3);
            }
            ToastTone::Success => {
                line(-3.2, 0.0, -0.8, 2.4);
                line(-0.8, 2.4, 3.5, -2.2);
            }
            ToastTone::Error => {
                line(0.0, -3.6, 0.0, 0.9);
                ui.painter.fill_circle(cx, cy + 3.2, 0.85, &ink);
            }
            ToastTone::Warning => {}
        }
    }

    let text_r = Rect::new(r.x + text_x, r.y, width - padding, height);
    ui.painter
        .draw_text(message, text_r, font, TextAlign::Left, &color(t.text_1));
    if let Some((key, _)) = ui.toast_target {
        ui.push_hit(r, UiAction::RevealAnomaly(key));
    } else {
        ui.push_hit(r, UiAction::None);
        let link = Rect::new(
            r.x + width - link_w - close_w - 6.0,
            r.y + 4.0,
            link_w,
            r.h - 8.0,
        );
        if link.contains(ui.hover_pos.0, ui.hover_pos.1) {
            ui.painter.fill_rounded_rect(link, 5.0, &color(t.hover));
        }
        ui.painter
            .draw_text(details, link, font, TextAlign::Center, &color(t.accent));
        ui.push_hit(link, UiAction::ToggleMessageDetails);
    }
    if error {
        let close = Rect::new(r.x + width - 34.0, r.y + (height - 28.0) * 0.5, 28.0, 28.0);
        if close.contains(ui.hover_pos.0, ui.hover_pos.1) {
            ui.painter.fill_rounded_rect(close, 5.0, &color(t.hover));
        }
        let x = close.x + 14.0;
        let fg = color(t.text_2);
        ui.painter
            .draw_line(x - 3.5, cy - 3.5, x + 3.5, cy + 3.5, 1.4, &fg);
        ui.painter
            .draw_line(x - 3.5, cy + 3.5, x + 3.5, cy - 3.5, 1.4, &fg);
        ui.push_hit(close, UiAction::DismissErrorToast);
    }
}
