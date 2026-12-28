//! Shared toast notification used by both Fluent and Neutral frames.

use crate::painter::{Rect, TextAlign};
use crate::themes::shared::kit::{SMALL, alpha_mul};
use crate::{UiAction, VeltUi};
use velt_core::i18n;

pub(crate) fn draw_toast(ui: &mut VeltUi) {
    let t = ui.theme;
    let neutral = ui.is_neutral();
    if ui.any_overlay_open() {
        return;
    }
    let Some(toast) = &ui.status_toast else {
        return;
    };
    let alpha_v = ui.toast_alpha.clamp(0.0, 1.0);
    if alpha_v <= 0.02 {
        return;
    }
    let radius = if neutral { 10.0 } else { 8.0 };
    let details = ui.toast_target.is_none();
    let tw = (ui.painter.measure_text_width(toast, SMALL) + if details { 110.0 } else { 32.0 })
        .clamp(240.0, (ui.width - 36.0).clamp(240.0, 520.0));
    let th = 44.0;
    let tr = Rect::new(ui.width - tw - 16.0, ui.height - th - 16.0, tw, th);
    ui.painter.draw_shadow_rounded_rect(tr, radius, 0.7);
    let bg = alpha_mul(t.raised, alpha_v);
    ui.painter.fill_rounded_rect(tr, radius, &bg);
    let line = alpha_mul(t.border, alpha_v);
    ui.painter.stroke_rounded_rect(tr, radius, 1.0, &line);
    // 3px accent bar on the left edge (kept by neutral.css `.ui-toast`).
    let accent = alpha_mul(t.accent, alpha_v);
    ui.painter
        .fill_rounded_rect(Rect::new(tr.x, tr.y + 2.0, 3.0, tr.h - 4.0), 1.5, &accent);
    let fg = alpha_mul(t.text_1, alpha_v);
    ui.painter.draw_text(
        toast,
        Rect::new(
            tr.x + 16.0,
            tr.y,
            tw - if details { 100.0 } else { 32.0 },
            th,
        ),
        SMALL,
        TextAlign::Left,
        &fg,
    );
    if let Some((key, _)) = ui.toast_target {
        ui.push_hit(tr, UiAction::RevealAnomaly(key));
    } else {
        let link = alpha_mul(t.accent, alpha_v);
        ui.painter.draw_text(
            i18n::strings().ui_nav.details_f8,
            Rect::new(tr.x + tw - 84.0, tr.y, 68.0, th),
            SMALL,
            TextAlign::Right,
            &link,
        );
        ui.push_hit(tr, UiAction::ToggleMessageDetails);
    }
}
