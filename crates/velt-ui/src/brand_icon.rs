//! Original Velt application icon (`assets/velt-icon.svg`) rendered to RGBA once.
//!
//! The UI must show the same artwork as the desktop/application icon in every
//! theme instead of theme-specific hand-drawn bar marks, so the original SVG is
//! embedded and rasterized directly rather than re-approximated per theme.

use std::sync::OnceLock;

use velt_core::IconPixels;

const SVG: &str = include_str!("../../../assets/velt-icon.svg");
const VIEWBOX: f32 = 512.0;
const OUT_SIZE: usize = 128;
const SUB: usize = 3;

#[derive(Clone, Copy)]
struct Color {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

impl Color {
    const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    fn mix(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let a = self.a + (other.a - self.a) * t;
        // Interpolate straight colors; alpha-weighted to avoid dark fringes.
        if a <= f32::EPSILON {
            return Self::new(0.0, 0.0, 0.0, 0.0);
        }
        let w0 = self.a * (1.0 - t) / a;
        let w1 = other.a * t / a;
        Self::new(
            self.r * w0 + other.r * w1,
            self.g * w0 + other.g * w1,
            self.b * w0 + other.b * w1,
            a,
        )
    }

    fn scaled_alpha(self, factor: f32) -> Self {
        Self {
            a: (self.a * factor).clamp(0.0, 1.0),
            ..self
        }
    }
}

#[derive(Clone)]
struct Stop {
    offset: f32,
    color: Color,
}

#[derive(Clone, Copy)]
enum GradientKind {
    Linear { x1: f32, y1: f32, x2: f32, y2: f32 },
    Radial { cx: f32, cy: f32, r: f32 },
}

#[derive(Clone)]
struct Gradient {
    kind: GradientKind,
    stops: Vec<Stop>,
}

impl Gradient {
    fn sample(&self, x: f32, y: f32) -> Color {
        let t = match self.kind {
            GradientKind::Linear { x1, y1, x2, y2 } => {
                let dx = x2 - x1;
                let dy = y2 - y1;
                let den = dx * dx + dy * dy;
                if den <= f32::EPSILON {
                    0.0
                } else {
                    ((x - x1) * dx + (y - y1) * dy) / den
                }
            }
            GradientKind::Radial { cx, cy, r } => {
                if r <= f32::EPSILON {
                    0.0
                } else {
                    ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / r
                }
            }
        }
        .clamp(0.0, 1.0);

        let Some(first) = self.stops.first() else {
            return Color::new(0.0, 0.0, 0.0, 0.0);
        };
        if t <= first.offset {
            return first.color;
        }
        for pair in self.stops.windows(2) {
            let a = &pair[0];
            let b = &pair[1];
            if t <= b.offset {
                let span = (b.offset - a.offset).max(f32::EPSILON);
                return a.color.mix(b.color, (t - a.offset) / span);
            }
        }
        self.stops.last().map_or(first.color, |last| last.color)
    }
}

#[derive(Clone, Copy)]
enum Paint {
    Solid(Color),
    Gradient(usize),
}

#[derive(Clone)]
enum Shape {
    RoundRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        rx: f32,
        fill: Option<Paint>,
        fill_opacity: f32,
        stroke: Option<Paint>,
        stroke_width: f32,
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
        fill: Option<Paint>,
        fill_opacity: f32,
        stroke: Option<Paint>,
        stroke_width: f32,
        dash: Option<(f32, f32)>,
    },
}

struct Doc {
    gradients: Vec<Gradient>,
    shapes: Vec<Shape>,
}

/// Returns the rasterized original app icon (RGBA, top-down, 128x128).
pub(crate) fn velt_logo_pixels() -> &'static IconPixels {
    static PIXELS: OnceLock<IconPixels> = OnceLock::new();
    PIXELS.get_or_init(|| rasterize(&parse_svg(SVG)))
}

fn rasterize(doc: &Doc) -> IconPixels {
    let mut rgba = Vec::with_capacity(OUT_SIZE * OUT_SIZE * 4);
    let scale = VIEWBOX / OUT_SIZE as f32;
    let inv_samples = 1.0 / (SUB * SUB) as f32;
    for py in 0..OUT_SIZE {
        for px in 0..OUT_SIZE {
            let mut acc = [0.0_f32; 4];
            for sy in 0..SUB {
                for sx in 0..SUB {
                    let fx = (px as f32 + (sx as f32 + 0.5) / SUB as f32) * scale;
                    let fy = (py as f32 + (sy as f32 + 0.5) / SUB as f32) * scale;
                    let mut dst = [0.0_f32; 4];
                    for shape in &doc.shapes {
                        paint_shape(doc, shape, fx, fy, &mut dst);
                    }
                    for i in 0..4 {
                        acc[i] += dst[i];
                    }
                }
            }
            let a = acc[3] * inv_samples;
            if a > 0.0005 {
                let to_u8 = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
                rgba.push(to_u8(acc[0] * inv_samples / a));
                rgba.push(to_u8(acc[1] * inv_samples / a));
                rgba.push(to_u8(acc[2] * inv_samples / a));
                rgba.push(to_u8(a));
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    IconPixels {
        width: OUT_SIZE as u32,
        height: OUT_SIZE as u32,
        rgba,
    }
}

fn sample_paint(doc: &Doc, paint: Paint, x: f32, y: f32) -> Color {
    match paint {
        Paint::Solid(color) => color,
        Paint::Gradient(idx) => doc
            .gradients
            .get(idx)
            .map_or(Color::new(0.0, 0.0, 0.0, 0.0), |g| g.sample(x, y)),
    }
}

fn composite(dst: &mut [f32; 4], src: Color) {
    let a = src.a.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let inv = 1.0 - a;
    dst[0] = src.r * a + dst[0] * inv;
    dst[1] = src.g * a + dst[1] * inv;
    dst[2] = src.b * a + dst[2] * inv;
    dst[3] = a + dst[3] * inv;
}

fn round_rect_sdf(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (x - cx).abs() - (hw - r).max(0.0);
    let qy = (y - cy).abs() - (hh - r).max(0.0);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    ox.hypot(oy) + qx.max(qy).min(0.0) - r
}

fn paint_shape(doc: &Doc, shape: &Shape, x: f32, y: f32, dst: &mut [f32; 4]) {
    match *shape {
        Shape::RoundRect {
            x: rx0,
            y: ry0,
            w,
            h,
            rx,
            fill,
            fill_opacity,
            stroke,
            stroke_width,
        } => {
            let sdf = round_rect_sdf(
                x,
                y,
                rx0 + w * 0.5,
                ry0 + h * 0.5,
                w * 0.5,
                h * 0.5,
                rx.min(w * 0.5).min(h * 0.5),
            );
            if sdf <= 0.0
                && let Some(paint) = fill
            {
                let color = sample_paint(doc, paint, x, y).scaled_alpha(fill_opacity);
                composite(dst, color);
            }
            if stroke_width > 0.0
                && sdf.abs() <= stroke_width * 0.5
                && let Some(paint) = stroke
            {
                composite(dst, sample_paint(doc, paint, x, y));
            }
        }
        Shape::Circle {
            cx,
            cy,
            r,
            fill,
            fill_opacity,
            stroke,
            stroke_width,
            dash,
        } => {
            let dx = x - cx;
            let dy = y - cy;
            let dist = dx.hypot(dy);
            let sdf = dist - r;
            if sdf <= 0.0
                && let Some(paint) = fill
            {
                let color = sample_paint(doc, paint, x, y).scaled_alpha(fill_opacity);
                composite(dst, color);
            }
            if stroke_width > 0.0
                && sdf.abs() <= stroke_width * 0.5
                && let Some(paint) = stroke
            {
                let mut visible = true;
                if let Some((on, off)) = dash {
                    let period = on + off;
                    if period > 0.0 {
                        let mut angle = dy.atan2(dx);
                        if angle < 0.0 {
                            angle += std::f32::consts::TAU;
                        }
                        let arc = angle * r;
                        visible = (arc % period) <= on;
                    }
                }
                if visible {
                    composite(dst, sample_paint(doc, paint, x, y));
                }
            }
        }
    }
}

// ── Minimal SVG parsing for the embedded icon ───────────────────────────────

fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let key_bytes = key.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            let mut ks = i;
            while ks > 0 && bytes[ks - 1].is_ascii_whitespace() {
                ks -= 1;
            }
            let mut ke = ks;
            while ke > 0 && !bytes[ke - 1].is_ascii_whitespace() {
                ke -= 1;
            }
            if &bytes[ke..ks] == key_bytes {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                    let quote = bytes[j];
                    let vs = j + 1;
                    let mut ve = vs;
                    while ve < bytes.len() && bytes[ve] != quote {
                        ve += 1;
                    }
                    return Some(&tag[vs..ve]);
                }
            }
        }
        i += 1;
    }
    None
}

fn parse_f32(tag: &str, key: &str, default: f32) -> f32 {
    attr(tag, key)
        .and_then(|v| v.trim().parse::<f32>().ok())
        .unwrap_or(default)
}

fn parse_color(s: &str) -> Option<Color> {
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()? as f32 / 255.0;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()? as f32 / 255.0;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()? as f32 / 255.0;
    Some(Color::new(r, g, b, 1.0))
}

fn parse_offset(s: &str) -> f32 {
    let t = s.trim();
    if let Some(p) = t.strip_suffix('%') {
        p.parse::<f32>().map_or(0.0, |v| v / 100.0)
    } else {
        t.parse::<f32>().unwrap_or(0.0)
    }
}

struct OpenTag<'a> {
    pos: usize,
    attrs: &'a str,
}

fn open_tags<'a>(text: &'a str, name: &str) -> Vec<OpenTag<'a>> {
    let mut out = Vec::new();
    let needle = format!("<{name}");
    let mut search = 0usize;
    while let Some(rel) = text[search..].find(&needle) {
        let start = search + rel;
        let after = start + needle.len();
        let next = text.as_bytes().get(after).copied();
        if !matches!(next, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            search = after;
            continue;
        }
        let Some(gt_rel) = text[after..].find('>') else {
            break;
        };
        let gt = after + gt_rel;
        let mut attrs = &text[after..gt];
        if let Some(trimmed) = attrs.trim_end().strip_suffix('/') {
            attrs = trimmed;
        }
        out.push(OpenTag { pos: start, attrs });
        search = gt + 1;
    }
    out
}

fn element_bodies<'a>(svg: &'a str, name: &str) -> Vec<(&'a str, &'a str)> {
    let mut out = Vec::new();
    let close = format!("</{name}>");
    for tag in open_tags(svg, name) {
        let start = tag.pos + 1 + name.len();
        let Some(gt_rel) = svg[start..].find('>') else {
            continue;
        };
        let gt = start + gt_rel;
        if svg[..gt].trim_end().ends_with('/') {
            continue;
        }
        if let Some(end_rel) = svg[gt + 1..].find(&close) {
            let end = gt + 1 + end_rel;
            out.push((tag.attrs, &svg[gt + 1..end]));
        }
    }
    out
}

fn parse_stops(inner: &str) -> Vec<Stop> {
    let mut stops = Vec::new();
    for stop in open_tags(inner, "stop") {
        let offset = parse_offset(attr(stop.attrs, "offset").unwrap_or("0"));
        let mut color = attr(stop.attrs, "stop-color")
            .and_then(parse_color)
            .unwrap_or(Color::new(0.0, 0.0, 0.0, 1.0));
        color.a *= parse_f32(stop.attrs, "stop-opacity", 1.0).clamp(0.0, 1.0);
        stops.push(Stop { offset, color });
    }
    stops
}

fn parse_svg(svg: &str) -> Doc {
    let mut gradients = Vec::new();
    for (tag, inner) in element_bodies(svg, "linearGradient") {
        gradients.push(Gradient {
            kind: GradientKind::Linear {
                x1: parse_f32(tag, "x1", 0.0),
                y1: parse_f32(tag, "y1", 0.0),
                x2: parse_f32(tag, "x2", 1.0),
                y2: parse_f32(tag, "y2", 0.0),
            },
            stops: parse_stops(inner),
        });
    }
    for (tag, inner) in element_bodies(svg, "radialGradient") {
        gradients.push(Gradient {
            kind: GradientKind::Radial {
                cx: parse_f32(tag, "cx", 256.0),
                cy: parse_f32(tag, "cy", 256.0),
                r: parse_f32(tag, "r", 128.0),
            },
            stops: parse_stops(inner),
        });
    }

    let parse_paint = |s: &str| -> Option<Paint> {
        let t = s.trim();
        if t.eq_ignore_ascii_case("none") || t.is_empty() {
            return None;
        }
        if let Some(id) = t.strip_prefix("url(#").and_then(|v| v.strip_suffix(')')) {
            for (idx, tag) in open_tags(svg, "linearGradient")
                .into_iter()
                .chain(open_tags(svg, "radialGradient"))
                .enumerate()
            {
                if attr(tag.attrs, "id") == Some(id) {
                    return Some(Paint::Gradient(idx));
                }
            }
            return None;
        }
        parse_color(t).map(Paint::Solid)
    };

    let mut events: Vec<(usize, Shape)> = Vec::new();
    for tag in open_tags(svg, "rect") {
        let x = parse_f32(tag.attrs, "x", 0.0);
        let y = parse_f32(tag.attrs, "y", 0.0);
        let w = parse_f32(tag.attrs, "width", 0.0);
        let h = parse_f32(tag.attrs, "height", 0.0);
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        events.push((
            tag.pos,
            Shape::RoundRect {
                x,
                y,
                w,
                h,
                rx: parse_f32(tag.attrs, "rx", 0.0),
                fill: attr(tag.attrs, "fill").and_then(parse_paint),
                fill_opacity: parse_f32(tag.attrs, "fill-opacity", 1.0),
                stroke: attr(tag.attrs, "stroke").and_then(parse_paint),
                stroke_width: parse_f32(tag.attrs, "stroke-width", 0.0),
            },
        ));
    }
    for tag in open_tags(svg, "circle") {
        let dash = attr(tag.attrs, "stroke-dasharray").and_then(|s| {
            let mut it = s
                .split(|c: char| c.is_ascii_whitespace() || c == ',')
                .filter(|v| !v.is_empty())
                .filter_map(|v| v.parse::<f32>().ok());
            Some((it.next()?, it.next()?))
        });
        events.push((
            tag.pos,
            Shape::Circle {
                cx: parse_f32(tag.attrs, "cx", 0.0),
                cy: parse_f32(tag.attrs, "cy", 0.0),
                r: parse_f32(tag.attrs, "r", 0.0),
                fill: attr(tag.attrs, "fill").and_then(parse_paint),
                fill_opacity: parse_f32(tag.attrs, "fill-opacity", 1.0),
                stroke: attr(tag.attrs, "stroke").and_then(parse_paint),
                stroke_width: parse_f32(tag.attrs, "stroke-width", 0.0),
                dash,
            },
        ));
    }
    events.sort_by_key(|(pos, _)| *pos);
    Doc {
        gradients,
        shapes: events.into_iter().map(|(_, s)| s).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(px: &IconPixels, svg_x: f32, svg_y: f32) -> [u8; 4] {
        let x = ((svg_x / VIEWBOX) * px.width as f32) as usize;
        let y = ((svg_y / VIEWBOX) * px.height as f32) as usize;
        let i = (y * px.width as usize + x) * 4;
        [px.rgba[i], px.rgba[i + 1], px.rgba[i + 2], px.rgba[i + 3]]
    }

    #[test]
    fn original_logo_raster_contains_official_artwork() {
        let px = velt_logo_pixels();
        assert_eq!((px.width, px.height), (OUT_SIZE as u32, OUT_SIZE as u32));
        assert_eq!(px.rgba.len(), OUT_SIZE * OUT_SIZE * 4);

        // Transparent outside the rounded-square ceramic background.
        assert_eq!(pixel(px, 8.0, 8.0)[3], 0);

        // Ceramic light background and the dark left bar.
        let bg = pixel(px, 256.0, 42.0);
        assert_eq!(bg[3], 255);
        assert!(bg[0] > 220 && bg[1] > 220 && bg[2] > 220, "bg={bg:?}");
        let ink = pixel(px, 151.0, 256.0);
        assert_eq!(ink[3], 255);
        assert!(ink[0] < 70 && ink[1] < 70 && ink[2] < 80, "ink={ink:?}");

        // The tallest peak bar keeps the blue gradient from the source SVG.
        let peak = pixel(px, 221.0, 256.0);
        assert_eq!(peak[3], 255);
        assert!(
            peak[2] > peak[0] + 60,
            "expected blue peak bar, got {peak:?}"
        );
    }
}
