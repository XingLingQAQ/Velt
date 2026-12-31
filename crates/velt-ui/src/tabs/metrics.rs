//! Shared two-line resource readings for Processes and Performance.

use crate::painter::{FontStyle, Painter, Rect, TextAlign, horizon_plot};
use crate::theme::Theme;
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
    let digits = text.strip_prefix('≥').unwrap_or(text);
    if !digits.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return (text, "");
    }
    let end = text.len() - digits.len()
        + digits
            .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ','))
            .unwrap_or(digits.len());
    (&text[..end], text[end..].trim_start())
}

fn metric_pad(cell: Rect) -> f32 {
    if cell.w < 158.0 { 8.0 } else { 12.0 }
}

/// Use a fixed right anchor across rows. Never encroach on text in a narrow column.
fn meter_rect(cell: Rect, text_left: f32, reserve: f32, share: f32) -> Option<Rect> {
    if !(0.04..=1.0).contains(&share) {
        return None;
    }
    let right = cell.x + cell.w - reserve;
    let available = right - cell.x - 12.0;
    if available < 10.0 || right > text_left - 4.0 {
        return None;
    }
    let width = (available * share).max(1.0);
    Some(Rect::new(
        right - width,
        (cell.y + (cell.h - 3.0) * 0.5).round(),
        width,
        3.0,
    ))
}

#[derive(Default)]
pub(super) struct TableReading {
    pub lead: bool,
    pub peak: bool,
    pub share: f32,
}

impl TableReading {
    pub fn draw(&self, painter: &Painter, t: &Theme, cell: Rect, text: &str) {
        let (number, unit) = split_figure_unit(text);
        let strong = self.lead || self.peak;
        let style = if strong {
            FontStyle::PaperStrong
        } else {
            FontStyle::PaperValue
        };
        let missing = matches!(text, "–" | "—");
        let accent = self.lead
            && self.peak
            && !t.high_contrast
            && crate::themes::contrast(t.accent, t.selected) >= 4.5;
        let color = if missing && !t.high_contrast {
            fade_color(t.text_3, 0.55)
        } else if accent {
            t.accent
        } else if strong || t.high_contrast {
            t.ink
        } else {
            t.text_2
        };
        let scale = painter.font_scale();
        let number_w = painter.measure_text_width(number, style).ceil() + 2.0;
        let unit_w = if unit.is_empty() {
            0.0
        } else {
            painter
                .measure_text_width(unit, FontStyle::PaperCaption)
                .ceil()
                + 3.0
        };
        let unit_slot = if unit.ends_with("/s") {
            37.0
        } else if unit.is_empty() || unit == "%" {
            0.0
        } else {
            25.0
        };
        let preferred = super::metric_inset(cell.w);
        let pad = (cell.w - number_w - unit_w - 3.0).clamp(3.0, preferred);
        let right = cell.x + cell.w - pad;
        let room = right - cell.x - 3.0;
        if room < number_w + unit_w {
            let r = Rect::new(cell.x + 3.0, cell.y, cell.w - 6.0, cell.h);
            if painter
                .measure_text_width(text, FontStyle::PaperCaption)
                .ceil()
                <= r.w
            {
                painter.draw_text(text, r, FontStyle::PaperCaption, TextAlign::Right, &color);
            } else {
                painter.draw_fitted_text(text, r, color);
            }
            return;
        }
        let slot = unit_w.max(unit_slot * scale).min(room - number_w);
        let left = right - slot - number_w;
        // A transfer rate has a longer unit and can carry a lower-bound sign.
        // Reserve that space for the whole column, including measured zeroes.
        let reserve = if unit.ends_with("/s") {
            90.0
        } else if unit == "%" && cell.w < 108.0 {
            60.0
        } else {
            72.0
        } * scale;
        if self.lead
            && let Some(bar) = meter_rect(cell, left, reserve, self.share)
        {
            let ink = if t.high_contrast {
                t.ink
            } else if self.peak {
                color
            } else {
                fade_color(t.ink, 0.34)
            };
            painter.fill_rect(bar, &ink);
        }
        painter.draw_text(
            number,
            Rect::new(left, cell.y, number_w, cell.h),
            style,
            TextAlign::Right,
            &color,
        );
        if !unit.is_empty() {
            painter.draw_text(
                unit,
                Rect::new(right - unit_w, cell.y + 0.5, unit_w, cell.h),
                FontStyle::PaperCaption,
                TextAlign::Right,
                &t.text_3,
            );
        }
    }
}

impl VeltUi {
    pub(super) fn draw_metric_rule(&self, cell: Rect) {
        let pad = metric_pad(cell);
        self.painter.fill_rect(
            Rect::new(
                (cell.x + pad).round(),
                cell.y.round(),
                (cell.w - 2.0 * pad).max(1.0),
                2.0,
            ),
            &self.theme.ink,
        );
    }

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
        let pad = metric_pad(cell);
        let x = cell.x + pad;
        let width = (cell.w - 2.0 * pad).max(1.0);
        let y = cell.y + (cell.h - 46.0) * 0.5 + if cell.h <= 50.0 { 1.0 } else { 0.0 };
        let (num, unit) = split_figure_unit(reading.value);
        let unit_w = if unit.is_empty() {
            0.0
        } else {
            self.painter
                .measure_text_width(unit, FontStyle::PaperCaption)
                .ceil()
                + 5.0
        };
        let mut style = if active {
            FontStyle::PaperReadingStrong
        } else {
            FontStyle::PaperReading
        };
        let numeric = num
            .trim_start_matches('≥')
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_digit);
        if !numeric || self.painter.measure_text_width(num, style) + unit_w + 2.0 > width {
            style = if self.painter.measure_text_width(num, FontStyle::KpiValue) + unit_w + 2.0
                <= width
            {
                FontStyle::KpiValue
            } else {
                FontStyle::BodyMedium
            };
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
                    FontStyle::PaperCaption,
                    TextAlign::Left,
                    &t.text_2,
                );
            }
        } else {
            self.painter.draw_text(
                reading.value,
                value_rect,
                FontStyle::PaperCaption,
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
            .measure_text_width(reading.label, FontStyle::PaperCaption)
            .ceil()
            + 2.0)
            .min(width);
        self.painter.draw_text(
            reading.label,
            Rect::new(x, y + 28.0, label_w, 18.0),
            FontStyle::PaperCaption,
            TextAlign::Left,
            &fg,
        );
        let remaining = width - label_w - 5.0 - if jump { 18.0 } else { 0.0 };
        let fits = |detail: &str| {
            self.painter
                .measure_text_width(detail, FontStyle::PaperCaption)
                .ceil()
                + 1.0
                <= remaining
        };
        let mut detail = reading.detail;
        // Preserve the capacity on small screens when dropping trailing zeroes
        // makes it fit. Never round away a meaningful decimal or clip a unit.
        if detail.starts_with("/ ")
            && !fits(detail)
            && let Some((whole, unit)) = detail.split_once(".00 ")
        {
            self.fmt_buf.clear();
            let _ = write!(self.fmt_buf, "{whole} {unit}");
            detail = &self.fmt_buf;
        }
        if !detail.is_empty() && fits(detail) {
            self.painter.draw_text(
                detail,
                Rect::new(x + label_w + 5.0, y + 28.0, remaining, 18.0),
                FontStyle::PaperCaption,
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
        assert_eq!(split_figure_unit("≥1.3 MiB/s"), ("≥1.3", "MiB/s"));
        assert_eq!(split_figure_unit("—"), ("—", ""));
        assert_eq!(split_figure_unit("0 B/s"), ("0", "B/s"));
        assert_eq!(split_figure_unit("17.2%"), ("17.2", "%"));
        assert_eq!(split_figure_unit("123.45 MiB/s"), ("123.45", "MiB/s"));
        assert_eq!(split_figure_unit("等待采样"), ("等待采样", ""));
    }

    #[test]
    fn occupancy_never_covers_a_reading_or_moves_its_anchor() {
        let cell = Rect::new(100., 30., 150., 35.);
        let full = meter_rect(cell, 184., 72., 1.).unwrap();
        let half = meter_rect(cell, 184., 72., 0.5).unwrap();
        assert_eq!(full.x, 112.);
        assert_eq!(full.w, 2. * half.w);
        assert_eq!(full.x + full.w, half.x + half.w);
        assert_eq!(full.y, 46.);
        for ratio in [0., 0.039, f32::NAN] {
            assert!(meter_rect(cell, 184., 72., ratio).is_none());
        }
        assert!(meter_rect(cell, 175., 72., 1.).is_none());
        assert!(meter_rect(Rect::new(0., 0., 84., 34.), 40., 72., 1.).is_none());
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
