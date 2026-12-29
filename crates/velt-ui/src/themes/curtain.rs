//! Velt+ runtime theme switch curtain, ported 1:1 from the prototype's
//! `SkinSwitch.tsx`: five Velt bars or four WinUI tiles sweep over the old
//! theme, the theme swaps underneath, then the curtain opens on the new one.

use std::time::Instant;

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::VeltUi;
use crate::painter::{Rect, TextAlign};
use crate::themes::{Theme, ThemeId, ThemeMode, ThemeStyle};

#[inline]
fn alpha(mut c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    c.a = a;
    c
}

#[inline]
fn mix(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

const IN: (f32, f32, f32, f32) = (0.7, 0.0, 0.2, 1.0);
const OUT: (f32, f32, f32, f32) = (0.1, 0.9, 0.2, 1.0);

fn bezier(c: (f32, f32, f32, f32), x: f32) -> f32 {
    let (x1, y1, x2, y2) = c;
    let x = x.clamp(0.0, 1.0);
    let f = |t: f32, a: f32, b: f32| {
        3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t
    };
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut t = x;
    for _ in 0..12 {
        if f(t, x1, x2) < x {
            lo = t;
        } else {
            hi = t;
        }
        t = (lo + hi) * 0.5;
    }
    f(t, y1, y2)
}

/// Timeline segment boundaries (seconds) for a transition to `style`.
struct Timing {
    cover: f32,
    settle: f32,
    resume: f32,
    total: f32,
}

const fn timing(style: ThemeStyle) -> Timing {
    match style {
        ThemeStyle::Paper => Timing {
            // 5 bars: grow 340ms stagger 35 → 480ms, expand 340ms stagger 20 → 900ms
            cover: 0.90,
            settle: 1.10,
            resume: 1.40,
            total: 2.18,
        },
        ThemeStyle::Fluent => Timing {
            // 4 tiles: appear 220ms stagger 35 → 325ms, expand 460ms delay 60 stagger 30 → 935ms
            cover: 0.935,
            settle: 1.135,
            resume: 1.435,
            total: 2.115,
        },
        ThemeStyle::Neutral => Timing {
            // Skeleton morph: veil 240ms, 10 blocks fade-in 240ms stagger 10,
            // settle, blocks slide 560ms stagger 14, veil + blocks fade out 300ms.
            cover: 0.30,
            settle: 0.35,
            resume: 1.06,
            total: 1.56,
        },
    }
}

pub(crate) struct ThemeTransition {
    pub to_id: ThemeId,
    pub to: ThemeStyle,
    pub started: Instant,
    pub switched: bool,
    pub label_color: D2D1_COLOR_F,
}

impl VeltUi {
    pub fn theme_switch_active(&self) -> bool {
        self.theme_switch.is_some()
    }

    /// Seconds until the curtain fully covers the content; the skin swaps
    /// shortly after that while the curtain stays closed.
    pub fn theme_switch_remaining_to_switch(&self) -> Option<f32> {
        let t = self.theme_switch.as_ref()?;
        if t.switched {
            return Some(0.0);
        }
        let tm = timing(t.to);
        Some((tm.cover - t.started.elapsed().as_secs_f32()).max(0.0))
    }

    /// Starts the animated full-screen curtain toward `to`. The visible theme
    /// stays on the old one until the curtain fully covers the frame.
    pub fn begin_theme_switch(&mut self, to: ThemeId) {
        if !self.motion_enabled {
            self.theme_switch = None;
            self.set_theme_id(to);
            return;
        }
        if self.theme.id == to {
            // The requested skin is already visible: cancel an unfinished cover
            // that was about to swap to a different target.
            self.theme_switch = None;
            return;
        }
        // Label ink: on-ink of the target theme in the current mode.
        let label_color = match (to.style(), self.theme.mode) {
            (ThemeStyle::Fluent, ThemeMode::Dark) => crate::themes::rgb(0x000000),
            _ => crate::themes::rgb(0xffffff),
        };
        self.theme_switch = Some(ThemeTransition {
            to_id: to,
            to: to.style(),
            started: Instant::now(),
            switched: false,
            label_color,
        });
        self.reset_strip_geometry();
        self.list_scroll.reset();
    }

    #[cfg(test)]
    pub(crate) fn finish_theme_switch(&mut self) {
        if let Some(t) = self.theme_switch.take() {
            self.set_theme_id(t.to_id);
        }
    }

    pub(crate) fn tick_theme_switch(&mut self) -> bool {
        let Some(t) = &mut self.theme_switch else {
            return false;
        };
        let tm = timing(t.to);
        let elapsed = t.started.elapsed().as_secs_f32();
        if !t.switched && elapsed >= tm.settle {
            t.switched = true;
            let to = t.to_id;
            let (mode, accent, custom) =
                (self.theme.mode, self.accent_color, self.custom_accent_hex);
            self.theme = Theme::for_theme(to, mode, accent, custom);
            self.reset_theme_layout();
        }
        if elapsed >= tm.total {
            self.theme_switch = None;
        }
        true
    }

    /// Draws the curtain + label over the already rendered frame.
    pub(crate) fn paint_theme_switch(&mut self) {
        let Some(t) = &self.theme_switch else {
            return;
        };
        let elapsed = t.started.elapsed().as_secs_f32();
        let tm = timing(t.to);
        let style = t.to;
        let switched = t.switched;
        let label_color = t.label_color;
        let w = self.width;
        let h = self.height;
        let full = Rect::new(0.0, 0.0, w, h);
        let t_paper = self.theme;

        // Old frame recedes (scale .94 + opacity .55 over 560ms): approximate
        // with a soft dim veil because D2D target transforms are not exposed.
        if !switched && elapsed < tm.resume && style != ThemeStyle::Neutral {
            let back = bezier((0.4, 0.0, 0.2, 1.0), (elapsed / 0.56).clamp(0.0, 1.0));
            if back > 0.001 {
                let basis = if style == ThemeStyle::Fluent {
                    curtain_color(t_paper.mode)
                } else {
                    t_paper.surface
                };
                let veil = mix(t_paper.sky, basis, 0.25);
                let c = D2D1_COLOR_F {
                    r: veil.r,
                    g: veil.g,
                    b: veil.b,
                    a: 0.55 * back,
                };
                self.painter.fill_rect(full, &c);
            }
        }

        match style {
            ThemeStyle::Paper => {
                self.paint_velt_bars(elapsed, tm.cover, tm.resume, tm.total, switched)
            }
            ThemeStyle::Fluent => {
                self.paint_fluent_tiles(elapsed, tm.cover, tm.resume, tm.total, switched)
            }
            ThemeStyle::Neutral => {
                self.paint_neutral_morph(elapsed, tm.settle, tm.resume);
                return;
            }
        }

        // Center label: "WinUI 3" / "Velt" fades in with the curtain cover and
        // fades out when the new frame is revealed.
        let (label_alpha, label_dy) = if elapsed < tm.cover {
            (0.0, 8.0)
        } else if elapsed < tm.settle {
            let k = bezier(OUT, ((elapsed - tm.cover) / 0.20).clamp(0.0, 1.0));
            (k, (1.0 - k) * 8.0)
        } else if elapsed < tm.resume {
            (1.0, 0.0)
        } else {
            let k = ((elapsed - tm.resume) / 0.13).clamp(0.0, 1.0);
            (1.0 - k, 0.0)
        };
        if label_alpha > 0.01 {
            let text = if style == ThemeStyle::Fluent {
                "WinUI 3"
            } else {
                "Velt"
            };
            let mut col = label_color;
            col.a = label_alpha;
            self.painter.draw_text(
                text,
                Rect::new(0.0, (h * 0.5 - 22.0 + label_dy).round(), w, 44.0),
                crate::painter::FontStyle::FluentSection,
                TextAlign::Center,
                &col,
            );
        }
    }

    /// Neutral skin morph: sheet veil + 10 skeleton blocks sliding from the old
    /// layout positions to the new neutral layout (prototype `SkinSwitch.morph`).
    fn paint_neutral_morph(&mut self, elapsed: f32, settle: f32, resume: f32) {
        let w = self.width;
        let h = self.height;
        let mode = self.theme.mode;
        let sheet = match mode {
            ThemeMode::Light => crate::themes::rgb(0xffffff),
            ThemeMode::Dark => crate::themes::rgb(0x0a0a0a),
        };
        let ink = match mode {
            ThemeMode::Light => crate::themes::rgb(0x0a0a0a),
            ThemeMode::Dark => crate::themes::rgb(0xfafafa),
        };
        // Veil: 0→1 over 240ms ease-out, hold, then 1→0 over 300ms.
        let veil_a = if elapsed < 0.24 {
            bezier((0.0, 0.0, 0.58, 1.0), elapsed / 0.24)
        } else if elapsed < resume {
            1.0
        } else {
            1.0 - bezier(
                (0.0, 0.0, 0.58, 1.0),
                ((elapsed - resume) / 0.30).clamp(0.0, 1.0),
            )
        };
        if veil_a > 0.002 {
            self.painter
                .fill_rect(Rect::new(0.0, 0.0, w, h), &alpha(sheet, veil_a));
        }
        let _ = settle;
        let block = mix(sheet, ink, 0.07);
        // Neutral target skeleton: sidebar, header, 4 metric cards, table, rows.
        let nav = 232.0_f32.min(w * 0.22);
        let sx = nav + 8.0;
        let sw = (w - sx - 8.0).max(80.0);
        let top = 8.0;
        let gap = 12.0_f32;
        let cw = ((sw - 48.0 - gap * 3.0) / 4.0).max(30.0);
        let card_y = top + 48.0 + 64.0;
        let mut new_r = [Rect::default(); 10];
        let mut old_r = [Rect::default(); 10];
        new_r[0] = Rect::new(0.0, 0.0, nav - 12.0, h - 16.0);
        new_r[1] = Rect::new(sx, top, sw, 48.0);
        for i in 0..4 {
            new_r[2 + i] = Rect::new(sx + 24.0 + i as f32 * (cw + gap), card_y, cw, 86.0);
        }
        new_r[6] = Rect::new(sx + 24.0, card_y + 98.0, sw - 48.0, 36.0);
        let table_y = card_y + 146.0;
        new_r[7] = Rect::new(
            sx + 24.0,
            table_y,
            sw - 48.0,
            (h - table_y - 24.0).max(60.0),
        );
        new_r[8] = Rect::new(sx + 24.0, table_y + 48.0, (sw - 48.0) * 0.48, 18.0);
        new_r[9] = Rect::new(sx + 24.0, table_y + 82.0, (sw - 48.0) * 0.72, 18.0);
        // Old layout blocks: full-width header, left list + graph + cards.
        old_r[0] = Rect::new(16.0, 0.0, w - 32.0, 48.0);
        old_r[1] = Rect::new(16.0, 64.0, w * 0.22, h - 80.0);
        for i in 0..4 {
            old_r[2 + i] = Rect::new(
                w * 0.25 + i as f32 * ((w * 0.73 - gap * 3.0) / 4.0),
                64.0,
                (w * 0.73 - gap * 3.0) / 4.0,
                96.0,
            );
        }
        old_r[6] = Rect::new(w * 0.25, 176.0, w * 0.73, 40.0);
        old_r[7] = Rect::new(w * 0.25, 232.0, w * 0.73, (h - 256.0).max(60.0));
        old_r[8] = Rect::new(w * 0.25 + 16.0, 264.0, w * 0.5, 20.0);
        old_r[9] = Rect::new(w * 0.25 + 16.0, 300.0, w * 0.62, 20.0);
        for i in 0..10 {
            // Appear: opacity 0→1 over 240ms, stagger 10ms.
            let a_p = ((elapsed - i as f32 * 0.010) / 0.24).clamp(0.0, 1.0);
            if a_p <= 0.0 {
                continue;
            }
            // Move: 560ms IN (0.65, 0, 0.15, 1) stagger 14ms starting 0.37s.
            let m_p = ((elapsed - 0.37 - i as f32 * 0.014) / 0.56).clamp(0.0, 1.0);
            let k = if elapsed < 0.37 {
                0.0
            } else {
                bezier((0.65, 0.0, 0.15, 1.0), m_p)
            };
            let a = old_r[i];
            let b = new_r[i];
            let r = Rect::new(
                a.x + (b.x - a.x) * k,
                a.y + (b.y - a.y) * k,
                a.w + (b.w - a.w) * k,
                a.h + (b.h - a.h) * k,
            );
            // Fade out after resume: 300ms, stagger 22ms.
            let out_p = ((elapsed - resume - i as f32 * 0.022) / 0.30).clamp(0.0, 1.0);
            let opacity = a_p * (1.0 - bezier((0.0, 0.0, 0.58, 1.0), out_p));
            if opacity > 0.002 && r.w > 1.0 && r.h > 1.0 {
                self.painter
                    .fill_rounded_rect(r, 10.0, &alpha(block, opacity));
            }
        }
    }

    fn paint_velt_bars(
        &mut self,
        elapsed: f32,
        cover: f32,
        resume: f32,
        total: f32,
        switched: bool,
    ) {
        let w = self.width;
        let h = self.height;
        let t = self.theme;
        const BARS: [f32; 5] = [34.0, 62.0, 88.0, 52.0, 26.0];
        let grow_end = 0.48_f32;
        let expand_start = grow_end;
        let _ = cover;
        let _ = switched;
        for (i, &bar) in BARS.iter().enumerate() {
            let x = (i as f32 * w / 5.0).round();
            let bw = (w / 5.0 + 1.0).ceil();
            let color = if i == 2 {
                t.accent
            } else {
                mix(
                    t.ink,
                    t.surface,
                    (i as i32 - 2).unsigned_abs() as f32 * 0.04,
                )
            };
            let frac = if elapsed < resume {
                if elapsed < grow_end {
                    let delay = i as f32 * 0.035;
                    let p = ((elapsed - delay) / 0.34).clamp(0.0, 1.0);
                    (bar / 100.0) * bezier(OUT, p)
                } else {
                    let delay = i as f32 * 0.020;
                    let p = ((elapsed - expand_start - delay) / 0.34).clamp(0.0, 1.0);
                    let from = bar / 100.0;
                    from + (1.0 - from) * bezier(IN, p)
                }
            } else {
                let delay = i as f32 * 0.055;
                let p = ((elapsed - resume - delay) / 0.56).clamp(0.0, 1.0);
                1.0 - bezier(IN, p)
            };
            let bh = (h * frac.clamp(0.0, 1.0)).round();
            if bh > 0.5 {
                // Bars are anchored to the top edge (clip-path inset from the bottom).
                self.painter.fill_rect(Rect::new(x, 0.0, bw, bh), &color);
            }
        }
        let _ = total;
    }

    fn paint_fluent_tiles(
        &mut self,
        elapsed: f32,
        cover: f32,
        resume: f32,
        total: f32,
        _switched: bool,
    ) {
        let w = self.width;
        let h = self.height;
        let mode = self.theme.mode;
        let accent = self.theme.accent;
        let curtain = curtain_color(mode);
        const LOGO: f32 = 58.0;
        const GAP: f32 = 3.0;
        const TONES: [f32; 4] = [74.0, 84.0, 92.0, 100.0];
        let hw = (w * 0.5 + 0.5).round();
        let hh = (h * 0.5 + 0.5).round();
        let appear_end = 0.325_f32;
        let expand_start = appear_end;
        let _ = cover;
        for (i, &tone) in TONES.iter().enumerate() {
            // 0 TL, 1 TR, 2 BL, 3 BR
            let qx = if i % 2 == 0 { 0.0 } else { hw };
            let qy = if i < 2 { 0.0 } else { hh };
            let qw = if i % 2 == 0 { hw } else { (w - hw).max(0.0) };
            let qh = if i < 2 { hh } else { (h - hh).max(0.0) };
            // Central WinUI logo square belonging to this quadrant.
            let lx = if i % 2 == 0 {
                hw - LOGO - GAP
            } else {
                hw + GAP
            };
            let ly = if i < 2 { hh - LOGO - GAP } else { hh + GAP };
            let color = mix(curtain, accent, tone / 100.0);
            let rect = if elapsed < resume {
                let (rx, ry, rw, rh) = if elapsed < appear_end {
                    let delay = i as f32 * 0.035;
                    let p = ((elapsed - delay) / 0.22).clamp(0.0, 1.0);
                    let k = bezier(OUT, p);
                    let cx0 = lx + LOGO * 0.5;
                    let cy0 = ly + LOGO * 0.5;
                    let scale = 0.7 + 0.3 * k;
                    let sw = LOGO * scale;
                    let sh = LOGO * scale;
                    (cx0 - sw * 0.5, cy0 - sh * 0.5, sw, sh)
                } else {
                    let delay = 0.06 + i as f32 * 0.030;
                    let p = ((elapsed - expand_start - delay) / 0.46).clamp(0.0, 1.0);
                    let k = bezier(IN, p);
                    let rx = lx + (qx - lx) * k;
                    let ry = ly + (qy - ly) * k;
                    let rw = LOGO + (qw - LOGO) * k;
                    let rh = LOGO + (qh - LOGO) * k;
                    (rx, ry, rw, rh)
                };
                let alpha_mul = ((elapsed - i as f32 * 0.035) / 0.22).clamp(0.0, 1.0);
                (rx, ry, rw, rh, alpha_mul)
            } else {
                // Open: shrink from the full quadrant toward its outer corner.
                let delay = i as f32 * 0.040;
                let p = ((elapsed - resume - delay) / 0.56).clamp(0.0, 1.0);
                let k = 1.0 - bezier(IN, p);
                let (ax, ay) = match i {
                    0 => (0.0, 0.0),
                    1 => (w, 0.0),
                    2 => (0.0, h),
                    _ => (w, h),
                };
                let rw = qw * k;
                let rh = qh * k;
                let rx = if i % 2 == 0 { ax } else { ax - rw };
                let ry = if i < 2 { ay } else { ay - rh };
                (rx, ry, rw, rh, 1.0)
            };
            let (rx, ry, rw, rh, am) = rect;
            if rw > 0.5 && rh > 0.5 && am > 0.001 {
                let col = alpha(color, (color.a * am).clamp(0.0, 1.0));
                self.painter.fill_rect(Rect::new(rx, ry, rw, rh), &col);
            }
        }
        let _ = total;
    }
}

/// `--curtain` token: light `#ffffff`, dark `#0a2a3c`.
fn curtain_color(mode: ThemeMode) -> D2D1_COLOR_F {
    match mode {
        ThemeMode::Light => crate::themes::rgb(0xffffff),
        ThemeMode::Dark => crate::themes::rgb(0x0a2a3c),
    }
}
