//! Fluent task-manager style area graph: solid grid, accent 1.5px curve,
//! 13% accent fill, optional dashed secondary series and hover readout.

use crate::VeltUi;
use crate::painter::{ChartColors, Rect};
#[cfg(feature = "theme-fluent")]
use crate::painter::{FontStyle, TextAlign};
use crate::themes::shared::kit::alpha;

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_graph(
    ui: &mut VeltUi,
    r: Rect,
    values: &[f32],
    max: f32,
    mini: bool,
    slot: usize,
    rev: u64,
    dashed: Option<&[f32]>,
) {
    let t = ui.theme;
    let accent = t.accent;
    if !mini {
        // Solid grid: 3 horizontal lines + 13 vertical lines (`--line`).
        for i in 1..4 {
            let y = (r.y + r.h * i as f32 * 0.25).round() + 0.5;
            ui.painter.draw_line(r.x, y, r.x + r.w, y, 1.0, &t.border);
        }
        for i in 0..=12 {
            let x = (r.x + r.w * i as f32 / 12.0).round() + 0.5;
            ui.painter.draw_line(x, r.y, x, r.y + r.h, 1.0, &t.border);
        }
    }
    let transparent = alpha(accent, 0.0);
    let values_clamped: [f32; 60] = {
        let mut out = [f32::NAN; 60];
        let n = values.len().min(60);
        out[..n].copy_from_slice(&values[..n]);
        out
    };
    let vals = &values_clamped[..values.len().min(60)];
    let max = max.max(0.001);
    ui.painter.draw_area_chart(
        slot.max(2),
        rev,
        r,
        vals,
        max,
        ChartColors {
            stroke: accent,
            fill: alpha(accent, 0.13),
            grid: transparent,
        },
    );
    if let Some(second) = dashed {
        let mut out = [f32::NAN; 60];
        let n = second.len().min(60);
        out[..n].copy_from_slice(&second[..n]);
        ui.painter
            .draw_dashed_line_chart(slot.max(2) + 1, rev, r, &out[..n], max, accent);
    }
}

/// Hover readout: vertical `--ink-3` line, 4px accent dot and a raised chip.
/// `values` are the displayed samples (left → right), `max` their ceiling.
#[cfg(feature = "theme-fluent")]
pub(crate) fn draw_hover(ui: &mut VeltUi, r: Rect, values: &[f32], max: f32, chip_text: &str) {
    let t = ui.theme;
    let (mx, my) = ui.hover_pos;
    if !r.contains(mx, my) || values.len() < 2 || max <= 0.0 {
        return;
    }
    let u = ((mx - r.x) / r.w).clamp(0.0, 1.0);
    let idx_f = u * (values.len() - 1) as f32;
    let i0 = idx_f.floor() as usize;
    let i1 = (i0 + 1).min(values.len() - 1);
    let frac = idx_f - i0 as f32;
    let v = values[i0] + (values[i1] - values[i0]) * frac;
    let pad_y = (r.h * 0.1).min(10.0);
    let usable_h = (r.h - pad_y * 2.0).max(1.0);
    let y = r.y + r.h - pad_y - (v / max).clamp(0.0, 1.0) * usable_h;
    let x = r.x + u * r.w;
    ui.painter.draw_line(x, r.y, x, r.y + r.h, 1.0, &t.text_3);
    ui.painter.fill_circle(x, y, 4.0, &t.accent);
    if !chip_text.is_empty() {
        let tw = ui
            .painter
            .measure_text_width(chip_text, FontStyle::FluentSmall)
            + 16.0;
        let cx = (x - tw * 0.5).clamp(r.x + 4.0, (r.x + r.w - tw - 4.0).max(r.x + 4.0));
        let chip = Rect::new(cx, r.y + 8.0, tw, 24.0);
        ui.painter.draw_shadow_rounded_rect(chip, 4.0, 0.35);
        ui.painter.fill_rounded_rect(chip, 4.0, &t.raised);
        ui.painter.stroke_rounded_rect(chip, 4.0, 1.0, &t.border);
        ui.painter.draw_text(
            chip_text,
            chip,
            FontStyle::FluentSmall,
            TextAlign::Center,
            &t.text_1,
        );
    }
}
