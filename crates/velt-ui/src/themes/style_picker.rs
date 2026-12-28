//! Shared Velt+ interface-style picker, ported 1:1 from the prototype
//! `src/components/StylePicker.tsx`. Only compiled with `theme-switcher`;
//! both the Velt and the WinUI 3 settings pages embed it.

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::painter::{FontStyle, Painter, Rect, TextAlign};
use crate::themes::{Theme, ThemeId};
use crate::{UiAction, VeltUi};

const MAX_W: f32 = 1024.0;
const GAP: f32 = 16.0;

#[inline]
fn alpha(mut c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    c.a = a;
    c
}

fn tr(zh: &'static str, en: &'static str) -> &'static str {
    velt_core::i18n::choose(zh, en)
}

pub(crate) fn group_title() -> &'static str {
    tr("界面风格", "Interface style")
}

pub(crate) fn group_hint() -> &'static str {
    tr(
        "布局和外观会一起切换，数据和设置不变。",
        "Changes layout and look together. Your data and settings stay the same.",
    )
}

fn card_width(inner_w: f32) -> f32 {
    let gw = inner_w.min(MAX_W);
    let visible = ThemeId::ALL.len().clamp(1, 3) as f32;
    if visible >= 1.0 {
        ((gw - GAP * (visible - 1.0)) / visible).floor().max(80.0)
    } else {
        gw
    }
}

pub(crate) fn picker_height(inner_w: f32) -> f32 {
    let cw = card_width(inner_w);
    let th = (cw * 132.0 / 240.0).round();
    th + 10.0 + 44.0
}

pub(crate) fn picker_width(inner_w: f32) -> f32 {
    let cw = card_width(inner_w);
    let visible = ThemeId::ALL.len().clamp(1, 3) as f32;
    (cw * visible + GAP * (visible - 1.0)).min(inner_w.min(MAX_W))
}

/// Draws the two skin cards (Velt + WinUI 3) and returns the consumed height.
pub(crate) fn draw(ui: &mut VeltUi, x: f32, y: f32, inner_w: f32) -> f32 {
    let t = ui.theme;
    let mode = ui.theme.mode;
    let accent = ui.accent_color;
    let custom = ui.custom_accent_hex;
    let current = ui.theme_id();
    let cw = card_width(inner_w);
    let th = (cw * 132.0 / 240.0).round();
    let block_h = picker_height(inner_w);
    let mut any_hover = false;
    for (i, &id) in ThemeId::ALL.iter().take(3).enumerate() {
        let cx = x + i as f32 * (cw + GAP);
        let thumb = Rect::new(cx, y, cw, th);
        let hovered = !ui.any_overlay_open() && thumb.contains(ui.hover_pos.0, ui.hover_pos.1);
        let tk = Theme::for_theme(id, mode, accent, custom);
        draw_thumb(&ui.painter, thumb, id, &tk);
        // Soft hairline frame so the thumbnail reads as a rounded tile on any backdrop.
        ui.painter
            .stroke_rounded_rect(thumb, 8.0, 1.0, &alpha(t.ink, 0.10));
        let on = id == current;
        // Radio (16px): on = ink disc + on-ink dot; off = 1px ink-3 ring (ink on hover).
        let rx = cx + 8.0;
        let ry = y + th + 10.0 + 10.0;
        if on {
            ui.painter.fill_circle(rx, ry, 8.0, &t.ink);
            ui.painter.fill_circle(rx, ry, 3.0, &t.ink_inv);
        } else {
            ui.painter
                .stroke_circle(rx, ry, 7.5, 1.0, if hovered { &t.ink } else { &t.text_3 });
        }
        let (name, desc) = copy_for(id);
        ui.painter.draw_text(
            name,
            Rect::new(cx + 26.0, y + th + 10.0, cw - 26.0, 22.0),
            if on {
                FontStyle::BodyMedium
            } else {
                FontStyle::Body
            },
            TextAlign::Left,
            &if on { t.ink } else { t.text_1 },
        );
        ui.painter.draw_text(
            desc,
            Rect::new(cx + 26.0, y + th + 32.0, cw - 26.0, 18.0),
            FontStyle::Small,
            TextAlign::Left,
            &t.text_2,
        );
        ui.push_hit(Rect::new(cx, y, cw, block_h), UiAction::SetThemeId(id));
        if hovered {
            any_hover = true;
        }
    }
    let _ = any_hover;
    block_h
}

fn copy_for(id: ThemeId) -> (&'static str, &'static str) {
    match id.style() {
        crate::themes::ThemeStyle::Paper => (
            "Velt",
            tr(
                "顶部导航，负载曲线贯穿页面",
                "Top navigation with a full-width load curve",
            ),
        ),
        crate::themes::ThemeStyle::Fluent => (
            "WinUI 3",
            tr(
                "左侧导航，Windows 11 的材质与控件",
                "Side navigation with Windows 11 materials and controls",
            ),
        ),
        _ => (
            tr("中性灰", "Neutral"),
            tr(
                "灰阶卡片与数据表格",
                "Greyscale cards and data tables, shadcn/ui style",
            ),
        ),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Thumbnails (viewBox 240 × 132, drawn with each skin's own tokens)
// ─────────────────────────────────────────────────────────────────────────────

fn draw_thumb(p: &Painter, rect: Rect, id: ThemeId, tk: &Theme) {
    let clip = p.push_clip(rect);
    let sx = rect.w / 240.0;
    let sy = rect.h / 132.0;
    match id.style() {
        crate::themes::ThemeStyle::Paper => velt_thumb(p, rect, tk, sx, sy),
        crate::themes::ThemeStyle::Fluent => fluent_thumb(p, rect, tk, sx, sy),
        _ => neutral_thumb(p, rect, tk, sx, sy),
    }
    drop(clip);
}

#[allow(clippy::too_many_arguments)]
fn rr(
    p: &Painter,
    origin: (f32, f32),
    sx: f32,
    sy: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: D2D1_COLOR_F,
) {
    p.fill_rounded_rect(
        Rect::new(origin.0 + x * sx, origin.1 + y * sy, w * sx, h * sy),
        radius * sx.min(sy),
        &color,
    );
}

fn velt_thumb(p: &Painter, r: Rect, tk: &Theme, sx: f32, sy: f32) {
    let o = (r.x, r.y);
    // Backdrop.
    p.fill_rect(r, &tk.sky_top);
    // Brand pill + nav items.
    rr(p, o, sx, sy, 12.0, 9.0, 22.0, 5.0, 2.5, tk.ink);
    for x in [44.0_f32, 66.0, 88.0, 110.0] {
        rr(p, o, sx, sy, x, 9.5, 15.0, 4.0, 2.0, alpha(tk.text_3, 0.6));
    }
    // Page heading.
    rr(p, o, sx, sy, 12.0, 24.0, 92.0, 7.0, 3.5, tk.ink);
    // Tabs / chips row.
    for (i, x) in [12.0_f32, 57.0, 102.0, 147.0, 192.0].iter().enumerate() {
        if i == 0 {
            rr(p, o, sx, sy, x - 5.0, 37.0, 42.0, 20.0, 4.0, tk.surface);
        }
        rr(
            p,
            o,
            sx,
            sy,
            *x,
            41.0,
            20.0,
            5.0,
            2.5,
            alpha(tk.ink, if i == 0 { 1.0 } else { 0.5 }),
        );
        rr(
            p,
            o,
            sx,
            sy,
            *x,
            50.0,
            28.0,
            3.0,
            1.5,
            alpha(tk.text_3, 0.5),
        );
    }
    // Horizon sheet fill + curve + peak dot.
    let pts: [(f32, f32); 17] = [
        (0.0, 74.0),
        (12.0, 74.0),
        (24.0, 71.5),
        (34.0, 66.5),
        (44.0, 63.8),
        (52.0, 63.0),
        (62.0, 65.8),
        (74.0, 70.2),
        (88.0, 72.8),
        (102.0, 73.6),
        (112.0, 72.0),
        (126.0, 69.2),
        (138.0, 68.0),
        (152.0, 69.2),
        (168.0, 72.0),
        (186.0, 74.0),
        (240.0, 77.4),
    ];
    let mut prev: Option<(f32, f32)> = None;
    for &(px, py) in &pts {
        let cur = (r.x + px * sx, r.y + py * sy);
        if let Some((qx, qy)) = prev {
            // Fill under the curve with the sheet colour.
            let (lx, hx) = if qx <= cur.0 {
                (qx, cur.0)
            } else {
                (cur.0, qx)
            };
            let top = qy.min(cur.1);
            p.fill_rect(
                Rect::new(lx, top, (hx - lx).max(0.5), r.y + r.h - top),
                &tk.surface,
            );
            p.draw_line(qx, qy, cur.0, cur.1, 1.4, &tk.ink);
        }
        prev = Some(cur);
    }
    p.fill_circle(r.x + 52.0 * sx, r.y + 63.0 * sy, 2.6 * sx, &tk.accent);
    // List rows (text bars + right-side tags).
    for (i, y) in [86.0_f32, 99.0, 112.0, 125.0].iter().enumerate() {
        rr(
            p,
            o,
            sx,
            sy,
            12.0,
            *y,
            56.0 - i as f32 * 8.0,
            4.0,
            2.0,
            tk.text_2,
        );
        for x in [150.0_f32, 182.0, 214.0] {
            let is_peak = i == 0 && x == 150.0;
            let col = if is_peak {
                tk.accent
            } else {
                alpha(tk.text_3, 0.55)
            };
            rr(p, o, sx, sy, x, *y, 14.0, 4.0, 2.0, col);
        }
    }
}

fn fluent_thumb(p: &Painter, r: Rect, tk: &Theme, sx: f32, sy: f32) {
    let o = (r.x, r.y);
    p.fill_rect(r, &tk.sky);
    // Search box.
    rr(p, o, sx, sy, 82.0, 5.0, 86.0, 9.0, 2.0, tk.surface);
    p.stroke_rounded_rect(
        Rect::new(r.x + 82.0 * sx, r.y + 5.0 * sy, 86.0 * sx, 9.0 * sy),
        2.0 * sx,
        1.0,
        &tk.border,
    );
    // Left nav selected tab + accent bar.
    rr(p, o, sx, sy, 4.0, 22.0, 48.0, 12.0, 2.0, tk.subtle);
    rr(p, o, sx, sy, 4.0, 25.0, 1.8, 6.0, 0.9, tk.accent);
    for (i, y) in [25.0_f32, 39.0, 53.0, 67.0, 81.0].iter().enumerate() {
        let icon_col = if i == 0 {
            tk.accent
        } else {
            alpha(tk.text_3, 0.6)
        };
        rr(p, o, sx, sy, 9.0, *y, 6.0, 6.0, 1.5, icon_col);
        rr(
            p,
            o,
            sx,
            sy,
            19.0,
            *y + 1.5,
            if i % 2 == 1 { 18.0 } else { 24.0 },
            3.5,
            1.75,
            alpha(tk.text_2, 0.7),
        );
    }
    // Layered content surface (M58 132V26q0-6 6-6h176v112Z).
    let layer = Rect::new(r.x + 58.0 * sx, r.y + 20.0 * sy, 182.0 * sx, 112.0 * sy);
    p.fill_rounded_rect(layer, 6.0 * sx, &tk.surface);
    p.stroke_rounded_rect(layer, 6.0 * sx, 1.0, &tk.border);
    // Heading.
    rr(p, o, sx, sy, 67.0, 28.0, 34.0, 7.0, 3.5, tk.ink);
    // Table card.
    let card = Rect::new(r.x + 67.0 * sx, r.y + 43.0 * sy, 164.0 * sx, 95.0 * sy);
    p.fill_rounded_rect(card, 4.0 * sx, &tk.card);
    p.stroke_rounded_rect(card, 4.0 * sx, 1.0, &tk.border);
    const HEAT: [f32; 6] = [0.42, 0.24, 0.14, 0.10, 0.08, 0.06];
    for (row, &heat) in HEAT.iter().enumerate() {
        rr(
            p,
            o,
            sx,
            sy,
            74.0,
            52.0 + row as f32 * 14.0,
            40.0 - row as f32 * 3.0,
            4.0,
            2.0,
            tk.text_2,
        );
        for col in 0..3usize {
            let a = heat * if col == 1 { 0.6 } else { 1.0 };
            rr(
                p,
                o,
                sx,
                sy,
                141.0 + col as f32 * 30.0,
                47.0 + row as f32 * 14.0,
                30.0,
                14.0,
                0.0,
                alpha(tk.accent, a),
            );
        }
    }
}
/// Neutral grey cards + data table thumbnail (prototype `NeutralThumb`, viewBox 240×132).
fn neutral_thumb(p: &Painter, r: Rect, tk: &Theme, sx: f32, sy: f32) {
    let o = (r.x, r.y);
    p.fill_rect(r, &tk.sky);
    // Logo tile + title bar.
    rr(p, o, sx, sy, 8.0, 9.0, 9.0, 9.0, 2.5, tk.ink);
    rr(p, o, sx, sy, 21.0, 11.5, 20.0, 4.0, 2.0, tk.text_2);
    // Selected sidebar block + 5 menu bars.
    rr(p, o, sx, sy, 5.0, 27.0, 42.0, 11.0, 3.0, tk.track);
    let widths = [28.0_f32, 22.0, 30.0, 20.0, 26.0];
    for (i, &w) in widths.iter().enumerate() {
        let y = 30.5 + i as f32 * 14.0;
        let c = if i == 0 {
            tk.ink
        } else {
            alpha(tk.text_3, 0.6)
        };
        rr(p, o, sx, sy, 10.0, y, w, 4.0, 2.0, c);
    }
    // Main sheet.
    let sheet = Rect::new(r.x + 52.0 * sx, r.y + 6.0 * sy, 182.0 * sx, 134.0 * sy);
    p.fill_rounded_rect(sheet, 6.0 * sx, &tk.surface);
    p.stroke_rounded_rect(sheet, 6.0 * sx, 1.0, &tk.card_line);
    // Four top cards.
    for i in 0..4usize {
        let x = 59.0 + i as f32 * 43.0;
        let card = Rect::new(r.x + x * sx, r.y + 14.0 * sy, 38.0 * sx, 27.0 * sy);
        p.fill_rounded_rect(card, 4.0 * sx, &tk.card);
        p.stroke_rounded_rect(card, 4.0 * sx, 1.0, &tk.card_line);
        rr(
            p,
            o,
            sx,
            sy,
            x + 5.0,
            19.0,
            13.0,
            3.0,
            1.5,
            alpha(tk.text_3, 0.7),
        );
        rr(p, o, sx, sy, x + 5.0, 26.0, 20.0, 6.0, 2.0, tk.ink);
    }
    // Large table card.
    let table = Rect::new(r.x + 59.0 * sx, r.y + 48.0 * sy, 167.0 * sx, 92.0 * sy);
    p.fill_rounded_rect(table, 4.0 * sx, &tk.card);
    p.stroke_rounded_rect(table, 4.0 * sx, 1.0, &tk.card_line);
    const ALPHA: [f32; 5] = [0.24, 0.16, 0.10, 0.07, 0.05];
    for (row, &row_alpha) in ALPHA.iter().enumerate() {
        let line_y = 62.0 + row as f32 * 15.0;
        p.draw_line(
            r.x + 59.0 * sx,
            r.y + line_y * sy,
            r.x + 226.0 * sx,
            r.y + line_y * sy,
            1.0,
            &tk.border,
        );
        // Checkbox.
        let cb = Rect::new(
            r.x + 65.0 * sx,
            r.y + (53.0 + row as f32 * 15.0) * sy,
            5.0 * sx,
            5.0 * sy,
        );
        p.stroke_rounded_rect(cb, 1.2 * sx, 0.8, &tk.text_3);
        // Name bar.
        let nw = (42.0 - row as f32 * 5.0).max(6.0);
        rr(
            p,
            o,
            sx,
            sy,
            76.0,
            53.5 + row as f32 * 15.0,
            nw,
            4.0,
            2.0,
            tk.text_2,
        );
        // Three metric blocks.
        for c in 0..3usize {
            rr(
                p,
                o,
                sx,
                sy,
                150.0 + c as f32 * 25.0,
                51.5 + row as f32 * 15.0,
                19.0,
                8.0,
                2.0,
                alpha(tk.ink, row_alpha),
            );
        }
    }
}
