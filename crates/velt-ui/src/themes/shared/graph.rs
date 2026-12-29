//! Fluent task-manager style area graph: solid grid, accent 1.5px curve,
//! 13% accent fill, optional dashed secondary series and hover readout.

use crate::VeltUi;
use crate::painter::{ChartColors, FontStyle, Rect, TextAlign};
use crate::themes::shared::kit::alpha;

const SECONDS: usize = 60;

fn recent_seconds(values: &[f32]) -> [f32; SECONDS] {
    let mut out = [f32::NAN; SECONDS];
    let n = values.len().min(SECONDS);
    out[SECONDS - n..].copy_from_slice(&values[values.len() - n..]);
    out
}

fn y_at(r: Rect, v: f32, max: f32) -> f32 {
    let pad = (r.h * 0.1).min(10.0);
    r.y + r.h - pad - (v / max).clamp(0.0, 1.0) * (r.h - 2.0 * pad).max(1.0)
}

fn x_at(r: Rect, i: usize) -> f32 {
    r.x + i as f32 * (r.w / (SECONDS - 1) as f32)
}

pub(crate) fn sample_at(r: Rect, cursor: (f32, f32), values: &[f32]) -> Option<(f32, f32)> {
    if r.w <= 1.0 || !r.contains(cursor.0, cursor.1) {
        return None;
    }
    let i = (((cursor.0 - r.x) / r.w).clamp(0.0, 1.0) * (SECONDS - 1) as f32).round() as usize;
    let n = values.len().min(SECONDS);
    let offset = i.checked_sub(SECONDS - n)?;
    let v = values[values.len() - n + offset];
    v.is_finite().then(|| (x_at(r, i), v))
}

fn draw_singletons(ui: &VeltUi, r: Rect, values: &[f32; SECONDS], max: f32) {
    // A finite second with no neighbour has no line segment, but is still a sample.
    for (i, &v) in values.iter().enumerate() {
        if v.is_finite()
            && (i == 0 || !values[i - 1].is_finite())
            && (i + 1 == SECONDS || !values[i + 1].is_finite())
        {
            ui.painter
                .fill_circle(x_at(r, i), y_at(r, v, max), 2.0, &ui.theme.accent);
        }
    }
}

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
    let vals = recent_seconds(values);
    let max = max.max(0.001);
    ui.painter.draw_area_chart(
        slot.max(2),
        rev,
        r,
        &vals,
        max,
        ChartColors {
            stroke: accent,
            fill: alpha(accent, 0.13),
            grid: transparent,
        },
    );
    draw_singletons(ui, r, &vals, max);
    if let Some(second) = dashed {
        let out = recent_seconds(second);
        let pad = (r.h * 0.1).min(10.0);
        let plot = Rect::new(r.x, r.y + pad, r.w, (r.h - 2.0 * pad).max(1.0));
        ui.painter
            .draw_dashed_line_chart(slot.max(2) + 1, rev, plot, &out, max, accent);
        draw_singletons(ui, r, &out, max);
    }
}

pub(crate) fn draw_hover(ui: &VeltUi, r: Rect, sample: (f32, f32), max: f32, chip_text: &str) {
    let t = ui.theme;
    let (x, v) = sample;
    let y = y_at(r, v, max);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_history_uses_the_last_seconds_and_hover_respects_gaps() {
        let r = Rect::new(20.0, 10.0, 590.0, 80.0);
        let values = [4.0, f32::NAN, 0.0];
        let aligned = recent_seconds(&values);
        assert!(aligned[..57].iter().all(|v| v.is_nan()));
        assert_eq!(aligned[57], 4.0);
        assert!(aligned[58].is_nan());
        assert_eq!(aligned[59], 0.0);
        assert_eq!(sample_at(r, (x_at(r, 56), 20.0), &values), None);
        assert_eq!(
            sample_at(r, (x_at(r, 57), 20.0), &values),
            Some((590.0, 4.0))
        );
        assert_eq!(sample_at(r, (x_at(r, 58), 20.0), &values), None);
        assert_eq!(sample_at(r, (609.5, 20.0), &values), Some((610.0, 0.0)));
        assert_eq!(sample_at(r, (609.5, 20.0), &[]), None);
    }
}
