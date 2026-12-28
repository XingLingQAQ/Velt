//! Shared two-line resource readings for Processes and Performance.

use crate::painter::{FontStyle, Rect, TextAlign, horizon_plot};
use crate::{Fixed, write_rate_unit};
use crate::{VeltUi, fade_color};
use std::fmt::Write;

/// Round edges, not widths, so resizing never changes which cell owns a pixel.
pub(super) fn metric_cell(strip: Rect, count: usize, index: f32) -> Rect {
    let gap = 4.0;
    let pitch = (strip.w + gap) / count as f32;
    let left = (strip.x + pitch * index).round();
    let right = (strip.x + pitch * (index + 1.0)).round() - gap;
    Rect::new(left, strip.y, (right - left).max(1.0), strip.h)
}

pub(super) struct Reading<'a> {
    pub label: &'a str,
    pub value: &'a str,
    pub detail: &'a str,
    pub history: &'a [f32],
    pub floor: f32,
}

fn split_figure_unit(text: &str) -> (&str, &str) {
    if !text.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return (text, "");
    }
    let end = text
        .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ','))
        .unwrap_or(text.len());
    (&text[..end], text[end..].trim_start())
}

impl VeltUi {
    /// Use the animated curve for geometry, but never report an intermediate
    /// animation frame as telemetry or attribute a system peak to a process.
    pub(super) fn draw_horizon_annotations(&mut self, r: Rect, series: &[f32], rate: bool) {
        if series.is_empty() || r.w < 100.0 || r.h <= 40.0 {
            return;
        }
        let t = self.theme;
        let plot = horizon_plot(r);
        let samples = &series[series.len().saturating_sub(60)..];
        let start = 60 - samples.len();
        let hover = !self.any_overlay_open()
            && !self.col_menu_open
            && r.contains(self.hover_pos.0, self.hover_pos.1);
        let index = if hover {
            let slot =
                (((self.hover_pos.0 - plot.x) / plot.w).clamp(0.0, 1.0) * 59.0).round() as usize;
            if slot < start || !samples[slot - start].is_finite() {
                return;
            }
            slot
        } else {
            let mut min = f32::INFINITY;
            let mut max = f32::NEG_INFINITY;
            let mut peak = 0;
            for (i, &v) in samples.iter().enumerate() {
                if v.is_finite() {
                    min = min.min(v);
                    if v > max {
                        max = v;
                        peak = i;
                    }
                }
            }
            if max <= min || self.horizon_target[start + peak] * (max - min) <= 0.05 * max {
                return;
            }
            start + peak
        };
        let value = samples[index - start];
        let x = plot.x + plot.w * index as f32 / 59.0;
        let y = plot.y + plot.h * (1.0 - self.horizon_curr[index]);
        let en = velt_core::i18n::is_en();
        self.fmt_buf.clear();
        if hover {
            let line_x = x.floor() + 0.5;
            self.painter.draw_line(
                line_x,
                r.y + 4.0,
                line_x,
                r.y + r.h,
                1.0,
                &fade_color(t.ink, 0.22),
            );
            if index == 59 {
                self.fmt_buf.push_str(if en { "Now · " } else { "刚才 · " });
            } else {
                let _ = write!(self.fmt_buf, "−{}s · ", 59 - index);
            }
        } else {
            self.fmt_buf.push_str(if en { "Peak " } else { "最高 " });
        }
        if rate {
            write_rate_unit(
                &mut self.fmt_buf,
                (value * 1_048_576.0) as u64,
                self.byte_unit,
            );
        } else {
            let _ = write!(self.fmt_buf, "{:.1}%", Fixed::new(value as f64));
        }
        self.painter.fill_circle(x, y, 5.0, &t.surface);
        self.painter.fill_circle(x, y, 3.2, &t.accent);
        let w = (self
            .painter
            .measure_text_width(&self.fmt_buf, FontStyle::Small)
            .ceil()
            + 16.0)
            .min(r.w - 16.0);
        let left = (x - w * 0.5).clamp(r.x + 8.0, r.x + r.w - w - 8.0);
        let top = if hover {
            r.y + 2.0
        } else {
            (y - 26.0).max(r.y)
        };
        let label = Rect::new(left, top, w, 20.0);
        if hover {
            self.painter.fill_rounded_rect(label, 6.0, &t.ink);
        }
        self.painter.draw_text(
            &self.fmt_buf,
            label,
            FontStyle::Small,
            TextAlign::Center,
            &if hover { t.ink_inv } else { t.text_2 },
        );
    }

    /// The number and its unit take priority over the optional miniature graph.
    pub(super) fn draw_reading(
        &mut self,
        slot: usize,
        cell: Rect,
        reading: Reading<'_>,
        active: bool,
        jump: bool,
    ) {
        let t = self.theme;
        let pad = if cell.w < 158.0 { 8.0 } else { 12.0 };
        let x = cell.x + pad;
        let width = (cell.w - 2.0 * pad).max(1.0);
        let y = cell.y + (cell.h - 46.0) * 0.5;
        let (num, unit) = split_figure_unit(reading.value);
        let unit_w = if unit.is_empty() {
            0.0
        } else {
            self.painter
                .measure_text_width(unit, FontStyle::Small)
                .ceil()
                + 5.0
        };
        let mut style = if cell.h >= 56.0 {
            FontStyle::Headline
        } else {
            FontStyle::KpiValue
        };
        let numeric = num.as_bytes().first().is_some_and(u8::is_ascii_digit);
        if !numeric || self.painter.measure_text_width(num, style) + unit_w + 2.0 > width {
            style = FontStyle::BodyMedium;
        }
        let fg = if active { t.text_1 } else { t.text_2 };
        let value_rect = Rect::new(x, y, width, 28.0);
        let mut occupied = width;
        if numeric && self.painter.measure_text_width(num, style) + unit_w + 2.0 <= width {
            let num_w = self.draw_rolling_text(slot, num, value_rect, style, TextAlign::Left, &fg);
            occupied = num_w + unit_w;
            if !unit.is_empty() {
                self.painter.draw_text(
                    unit,
                    Rect::new(x + num_w + 3.0, y + 9.0, unit_w, 18.0),
                    FontStyle::Small,
                    TextAlign::Left,
                    &t.text_2,
                );
            }
        } else {
            self.painter.draw_text(
                reading.value,
                value_rect,
                FontStyle::Small,
                TextAlign::Left,
                &fg,
            );
        }
        if width - occupied >= 56.0 && cell.w >= 160.0 {
            let tail = &reading.history[reading.history.len().saturating_sub(28)..];
            let peak = tail.iter().copied().fold(0.0_f32, f32::max);
            self.painter.draw_sparkline(
                Rect::new(x + width - 48.0, y + 5.0, 48.0, 18.0),
                tail,
                (peak * 1.12).max(reading.floor),
                1.25,
                fade_color(t.ink, if active { 0.80 } else { 0.45 }),
            );
        }
        let label_w = (self
            .painter
            .measure_text_width(reading.label, FontStyle::Small)
            .ceil()
            + 2.0)
            .min(width);
        self.painter.draw_text(
            reading.label,
            Rect::new(x, y + 28.0, label_w, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &fg,
        );
        let remaining = width - label_w - 5.0 - if jump { 18.0 } else { 0.0 };
        if remaining >= 32.0 && !reading.detail.is_empty() {
            self.painter.draw_text(
                reading.detail,
                Rect::new(x + label_w + 5.0, y + 28.0, remaining, 18.0),
                FontStyle::Small,
                TextAlign::Left,
                &t.text_3,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_and_pending_states_stay_intact() {
        assert_eq!(split_figure_unit("17.2%"), ("17.2", "%"));
        assert_eq!(split_figure_unit("123.45 MiB/s"), ("123.45", "MiB/s"));
        assert_eq!(split_figure_unit("等待采样"), ("等待采样", ""));
    }

    #[test]
    fn five_or_six_metrics_fill_the_strip_without_drift() {
        for width in [650., 719., 959., 1213., 1900.] {
            let strip = Rect::new(20., 0., width, 64.);
            for n in [5, 6] {
                let mut next = strip.x;
                for i in 0..n {
                    let rect = metric_cell(strip, n, i as f32);
                    assert_eq!(rect.x, next);
                    assert!((rect.w - (width + 4.) / n as f32 + 4.).abs() <= 1.);
                    next = rect.x + rect.w + 4.;
                }
                assert_eq!(next - 4., strip.x + width);
            }
        }
    }
}
