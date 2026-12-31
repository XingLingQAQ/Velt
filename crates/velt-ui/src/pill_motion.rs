//! Time-based choreography shared by native floating and taskbar widgets.
use std::time::{Duration, Instant};

use super::*;
use crate::theme::ThemeId;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct PillAnchor {
    pub right: bool,
    pub bottom: bool,
}

impl PillAnchor {
    pub fn place(self, canvas: (f32, f32), size: (f32, f32)) -> Rect {
        Rect::new(
            if self.right { canvas.0 - size.0 } else { 0.0 },
            if self.bottom { canvas.1 - size.1 } else { 0.0 },
            size.0,
            size.1,
        )
    }
}

#[derive(Clone, Copy)]
pub struct PillFace {
    pub theme: Theme,
    pub cfg: PillDisplayConfig,
    pub size: (f32, f32),
}

impl PillFace {
    pub fn new(theme: Theme, cfg: PillDisplayConfig, gpu: bool, disk: bool) -> Self {
        Self {
            size: pill_dimensions_for_theme(&theme, &cfg, gpu, disk),
            theme,
            cfg,
        }
    }

    fn shell(self) -> Shell {
        let (theme, bg, alpha) = pill_surface(&self.theme, self.cfg.surface);
        let dark = theme.mode == ThemeMode::Dark;
        let opacity = self.cfg.opacity_pct.clamp(20, 100) as f32 / 100.0 * alpha;
        let mut s = Shell {
            size: self.size,
            radius: pill_window_radius(&self.cfg, &self.theme, self.size.1),
            clear: D2D1_COLOR_F { a: 1.0, ..bg },
            border: theme.border_strong,
            inset: 0.5,
            sheen: 0.0,
            rim: 0.0,
        };
        if !theme.high_contrast {
            match theme.style() {
                ThemeStyle::Paper => {}
                ThemeStyle::Fluent => {
                    s.border = if dark {
                        white(0.11)
                    } else {
                        D2D1_COLOR_F {
                            a: 0.09,
                            ..Default::default()
                        }
                    };
                    s.inset = 0.0;
                    s.sheen = (if dark { 0.055 } else { 0.55 }) * opacity;
                    s.rim = (if dark { 0.14 } else { 0.72 }) * opacity;
                }
                ThemeStyle::Neutral => {
                    s.border = theme.border;
                    s.inset = 0.0;
                    s.rim = if dark { 0.08 * opacity } else { 0.0 };
                }
            }
        }
        s
    }
}

pub fn pill_window_radius(cfg: &PillDisplayConfig, theme: &Theme, height: f32) -> f32 {
    match (theme.style(), cfg.style) {
        (ThemeStyle::Fluent, PillStyle::Micro) => 6.0,
        (ThemeStyle::Fluent, _) => 10.0,
        (ThemeStyle::Neutral, PillStyle::Compact) => 12.0,
        (ThemeStyle::Neutral, PillStyle::Micro) => 10.0,
        (_, PillStyle::Compact) => height * 0.5,
        (_, PillStyle::Micro) => 8.0,
        (_, PillStyle::Card | PillStyle::Ring) => 14.0,
    }
}

fn white(a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a,
    }
}

#[derive(Clone, Copy)]
struct Shell {
    size: (f32, f32),
    radius: f32,
    clear: D2D1_COLOR_F,
    border: D2D1_COLOR_F,
    inset: f32,
    sheen: f32,
    rim: f32,
}

impl Shell {
    fn mix(self, to: Self, p: f32) -> Self {
        Self {
            size: (
                mix(self.size.0, to.size.0, p),
                mix(self.size.1, to.size.1, p),
            ),
            radius: mix(self.radius, to.radius, p),
            clear: color(self.clear, to.clear, p),
            border: color(self.border, to.border, p),
            inset: mix(self.inset, to.inset, p),
            sheen: mix(self.sheen, to.sheen, p),
            rim: mix(self.rim, to.rim, p),
        }
    }

    fn paint(self, p: &Painter, r: Rect) {
        p.fill_rounded_rect(r, self.radius, &self.clear);
        if self.sheen > 0.0 {
            let sheen = Rect::new(
                r.x + 1.0,
                r.y + 1.0,
                (r.w - 2.0).max(1.0),
                (r.h * 0.42).max(1.0),
            );
            p.fill_vertical_gradient(sheen, &white(self.sheen), &white(0.0));
        }
        let i = self.inset;
        p.stroke_rounded_rect(
            Rect::new(
                r.x + i,
                r.y + i,
                (r.w - 2.0 * i).max(1.0),
                (r.h - 2.0 * i).max(1.0),
            ),
            self.radius,
            1.0,
            &self.border,
        );
        let rim_inset = (self.radius * 0.85).min(r.w * 0.25);
        if self.rim > 0.0 && r.w > rim_inset * 2.0 + 4.0 {
            p.draw_line(
                r.x + rim_inset,
                r.y + 1.0,
                r.x + r.w - rim_inset,
                r.y + 1.0,
                1.0,
                &white(self.rim),
            );
        }
    }
}

pub(super) fn paint_native_pill_shell(
    p: &Painter,
    rect: Rect,
    theme: Theme,
    cfg: PillDisplayConfig,
) {
    PillFace {
        theme,
        cfg,
        size: (rect.w, rect.h),
    }
    .shell()
    .paint(p, rect);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Motion {
    Color,
    Shape,
    Neutral,
    Fluent,
    Paper,
}

impl Motion {
    fn between(from: Theme, to: Theme, shape: bool) -> Self {
        if from.style() != to.style() {
            match to.style() {
                ThemeStyle::Neutral => Self::Neutral,
                ThemeStyle::Fluent => Self::Fluent,
                ThemeStyle::Paper => Self::Paper,
            }
        } else if shape {
            Self::Shape
        } else {
            Self::Color
        }
    }

    fn duration(self) -> u64 {
        match self {
            Self::Color => 160,
            Self::Shape => 620,
            Self::Neutral => 750,
            _ => 850,
        }
    }
}

#[derive(Clone, Copy)]
struct Layer<T: Copy> {
    face: T,
    alpha: f32,
    dy: f32,
    enter_ms: Option<f32>,
}

const LAYERS: usize = 3;
type Stack<T> = [Option<Layer<T>>; LAYERS];
const BLOCKS: usize = velt_core::WIDGET_METRIC_COUNT + 2;

#[derive(Clone, Copy, Default)]
struct Bone {
    rect: Rect,
    alpha: f32,
}

type Bones = [Bone; BLOCKS];

#[derive(Clone, Copy, Default)]
struct Cover {
    parts: [(Rect, D2D1_COLOR_F); 5],
    alpha: f32,
}

#[derive(Clone, Copy)]
struct PillFrame {
    shell: Shell,
    faces: Stack<PillFace>,
    bones: Bones,
    cover: Cover,
}

impl PillFrame {
    fn steady(face: PillFace) -> Self {
        Self {
            shell: face.shell(),
            faces: single(face, 1.0, 0.0),
            bones: Bones::default(),
            cover: Cover::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct PillTransition {
    from: PillFrame,
    to: PillFace,
    started: Instant,
    motion: Motion,
    from_blocks: Bones,
    to_blocks: Bones,
    canvas: (f32, f32),
}

impl PillTransition {
    pub fn new(
        from: PillFace,
        to: PillFace,
        previous: Option<(Self, Instant)>,
        now: Instant,
        delay: Duration,
    ) -> Self {
        let frame = previous.map_or_else(|| PillFrame::steady(from), |(t, at)| t.frame(at));
        let prev_canvas = previous.map_or(from.size, |(t, _)| t.canvas);
        let base = frame.faces.iter().flatten().last().map_or(from, |l| l.face);
        Self {
            from: frame,
            to,
            started: now + delay,
            motion: Motion::between(from.theme, to.theme, from.cfg.style != to.cfg.style),
            from_blocks: pill_blocks(base),
            to_blocks: pill_blocks(to),
            canvas: (prev_canvas.0.max(to.size.0), prev_canvas.1.max(to.size.1)),
        }
    }

    pub fn is_active(self, now: Instant) -> bool {
        active(now, self.started, self.motion)
    }
    pub fn is_running(self, now: Instant) -> bool {
        now >= self.started && self.is_active(now)
    }
    pub fn start_without_curtain(&mut self, now: Instant) {
        self.started = self.started.min(now);
    }
    pub fn canvas_size(self) -> (f32, f32) {
        self.canvas
    }

    pub fn shell_geometry(self, now: Instant) -> ((f32, f32), f32) {
        let s = self.frame(now).shell;
        (s.size, s.radius)
    }

    fn frame(self, now: Instant) -> PillFrame {
        let ms = since(now, self.started);
        if ms == 0.0 {
            return self.from;
        }
        if !self.is_active(now) {
            return PillFrame::steady(self.to);
        }
        let mut f = self.from;
        let to = self.to.shell();
        match self.motion {
            Motion::Color => {
                let p = ease(step(ms, 0.0, 160.0));
                f.shell = f.shell.mix(to, p);
                f.faces = dissolve(f.faces, self.to, p);
                fade_bones(&mut f.bones, 1.0 - p);
                f.cover.alpha *= 1.0 - p;
            }
            Motion::Shape | Motion::Neutral => {
                f.shell = f.shell.mix(to, ease(step(ms, 90.0, 340.0)));
                f.faces = exchange(f.faces, self.to, ms, 90.0, 430.0, 190.0);
                f.cover.alpha *= 1.0 - step(ms, 0.0, 90.0);
                if self.motion == Motion::Neutral {
                    f.bones = morph_bones(f.bones, self.from_blocks, self.to_blocks, ms);
                } else {
                    fade_bones(&mut f.bones, 1.0 - step(ms, 0.0, 90.0));
                }
            }
            Motion::Fluent | Motion::Paper => {
                f.shell = f.shell.mix(to, ease(step(ms, 276.0, 150.0)));
                if ms >= 276.0 {
                    f.faces = exchange([None; LAYERS], self.to, ms, 1.0, 435.0, 300.0);
                }
                fade_bones(&mut f.bones, 1.0 - step(ms, 0.0, 90.0));
                let start = if f.cover.alpha > 0.0 && f.cover.parts.iter().any(|(r, _)| r.w > 0.0) {
                    62.0
                } else {
                    0.0
                };
                if ms < start {
                    f.cover.alpha *= 1.0 - ease(step(ms, 0.0, start));
                } else {
                    f.cover = curtain(self.motion, self.to.theme, f.shell.size, ms, start);
                }
            }
        }
        f
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(
        self,
        p: &Painter,
        now: Instant,
        viewport: (f32, f32),
        anchor: PillAnchor,
        metrics: PillMetrics,
        cpu: f32,
        mem: f32,
        text: &mut String,
    ) {
        let f = self.frame(now);
        let shell = anchor.place(viewport, f.shell.size);
        let _clip = p.push_clip(shell);
        f.shell.paint(p, shell);
        for layer in f.faces.iter().flatten() {
            let mut r = anchor.place(viewport, layer.face.size);
            let (alpha, dy) = entrance(layer.enter_ms, 0, 190.0);
            let _alpha = p.push_opacity(shell, alpha * layer.alpha);
            r.y += dy + layer.dy;
            draw_floating_pill_contents(
                p,
                &layer.face.theme,
                r,
                &layer.face.cfg,
                metrics,
                cpu,
                mem,
                text,
                None,
                None,
                false,
            );
        }
        paint_bones(p, shell, f.bones, f.shell.border);
        for (r, ink) in f.cover.parts {
            if r.w > 0.0 && r.h > 0.0 && f.cover.alpha > 0.0 {
                p.fill_rect(
                    Rect::new(shell.x + r.x, shell.y + r.y, r.w, r.h),
                    &D2D1_COLOR_F {
                        a: f.cover.alpha,
                        ..ink
                    },
                );
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct TaskbarFace {
    pub theme: Theme,
    pub dark: bool,
}

#[derive(Clone, Copy)]
pub struct TaskbarFrame {
    faces: Stack<TaskbarFace>,
    bg: D2D1_COLOR_F,
    bones: Bones,
    bone_ink: D2D1_COLOR_F,
}

#[derive(Clone, Copy)]
pub struct TaskbarTransition {
    from: TaskbarFrame,
    old: TaskbarFace,
    to: TaskbarFace,
    started: Instant,
    motion: Motion,
}

impl TaskbarTransition {
    pub fn new(
        from: TaskbarFace,
        to: TaskbarFace,
        previous_frame: Option<TaskbarFrame>,
        start: Instant,
    ) -> Self {
        Self {
            from: previous_frame.unwrap_or(TaskbarFrame {
                faces: single(from, 1.0, 0.0),
                bg: taskbar_clear_color(from.dark),
                bones: Bones::default(),
                bone_ink: from.theme.border_strong,
            }),
            old: from,
            to,
            started: start,
            motion: Motion::between(from.theme, to.theme, false),
        }
    }

    pub fn is_active(self, now: Instant) -> bool {
        active(now, self.started, self.motion)
    }
    pub fn is_running(self, now: Instant) -> bool {
        now >= self.started && self.is_active(now)
    }
    pub fn start_without_curtain(&mut self, now: Instant) {
        let offset = if self.motion == Motion::Color { 0 } else { 60 };
        self.started = self.started.min(now + Duration::from_millis(offset));
    }

    pub(super) fn clear_color(self, now: Instant) -> D2D1_COLOR_F {
        let blend = ease(step(since(now, self.started), 0.0, 160.0));
        color(self.from.bg, taskbar_clear_color(self.to.dark), blend)
    }

    fn frame(self, now: Instant, slots: [Bones; 2]) -> TaskbarFrame {
        let ms = since(now, self.started);
        if ms == 0.0 {
            return self.from;
        }
        if !self.is_active(now) {
            return TaskbarFrame {
                faces: single(self.to, 1.0, 0.0),
                bg: taskbar_clear_color(self.to.dark),
                bones: Bones::default(),
                bone_ink: self.to.theme.border_strong,
            };
        }
        let p = ease(step(ms, 0.0, 160.0));
        let (faces, bones) = match self.motion {
            Motion::Color => {
                let mut bones = self.from.bones;
                fade_bones(&mut bones, 1.0 - p);
                (dissolve(self.from.faces, self.to, p), bones)
            }
            Motion::Neutral => (
                exchange(self.from.faces, self.to, ms, 90.0, 430.0, 220.0),
                morph_bones(self.from.bones, slots[0], slots[1], ms),
            ),
            _ => {
                let mut bones = self.from.bones;
                fade_bones(&mut bones, 1.0 - ease(step(ms, 0.0, 110.0)));
                (
                    exchange(self.from.faces, self.to, ms, 110.0, 115.0, 330.0),
                    bones,
                )
            }
        };
        TaskbarFrame {
            faces,
            bg: self.clear_color(now),
            bones,
            bone_ink: color(self.from.bone_ink, self.to.theme.border_strong, p),
        }
    }

    /// Last frame to fall back to if a second switch arrives before the first paint.
    pub fn starting_frame(self) -> TaskbarFrame {
        self.from
    }

    /// All readout faces that can still be painted during an interrupted transition.
    pub fn include_dock_sizes(
        self,
        mut size: (f32, f32),
        cfg: &TaskbarDisplayConfig,
        gpu: bool,
        disk: bool,
    ) -> (f32, f32) {
        for theme in self.from.faces.iter().flatten().map(|l| l.face.theme) {
            let d = taskbar_dimensions_for_theme(&theme, cfg, gpu, disk);
            size = (size.0.max(d.0), size.1.max(d.1));
        }
        size
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(
        self,
        p: &Painter,
        now: Instant,
        rect: Rect,
        cfg: &TaskbarDisplayConfig,
        metrics: PillMetrics,
        cpu: f32,
        mem: f32,
        text: &mut String,
        layout: &mut TaskbarLayoutCache,
    ) -> TaskbarFrame {
        let slots = if self.motion == Motion::Neutral {
            layout.slots(p, self.old, self.to, rect, cfg, metrics, cpu, mem, text)
        } else {
            [Bones::default(); 2]
        };
        let frame = self.frame(now, slots);
        let _clip = p.push_clip(rect);
        for l in frame.faces.iter().flatten() {
            let motion = TaskbarReadoutMotion {
                alpha: l.alpha,
                dy: l.dy,
                enter_ms: l.enter_ms,
                capture: None,
            };
            draw_native_taskbar_face(
                p,
                l.face,
                rect,
                cfg,
                metrics,
                cpu,
                mem,
                text,
                false,
                Some(motion),
            );
        }
        paint_bones(p, rect, frame.bones, frame.bone_ink);
        frame
    }
}

/// Neutral's skeleton follows the same slots that the actual readouts use.
/// Layout-only passes run on size/setting changes, not on every frame.
#[derive(Default)]
pub(super) struct TaskbarLayoutCache {
    key: Option<([f32; 4], TaskbarDisplayConfig, ThemeId, ThemeId, bool, bool)>,
    slots: [Bones; 2],
}

impl TaskbarLayoutCache {
    #[allow(clippy::too_many_arguments)]
    fn slots(
        &mut self,
        p: &Painter,
        from: TaskbarFace,
        to: TaskbarFace,
        rect: Rect,
        cfg: &TaskbarDisplayConfig,
        metrics: PillMetrics,
        cpu: f32,
        mem: f32,
        text: &mut String,
    ) -> [Bones; 2] {
        let key = (
            [rect.x, rect.y, rect.w, rect.h],
            *cfg,
            from.theme.id,
            to.theme.id,
            metrics.gpu_pct.is_some(),
            metrics.disk_pct.is_some(),
        );
        if self.key != Some(key) {
            self.key = Some(key);
            self.slots = [from, to].map(|face| {
                let capture = std::cell::RefCell::new(Bones::default());
                p.measure_only(|| {
                    draw_native_taskbar_face(
                        p,
                        face,
                        rect,
                        cfg,
                        metrics,
                        cpu,
                        mem,
                        text,
                        false,
                        Some(TaskbarReadoutMotion {
                            alpha: 1.0,
                            dy: 0.0,
                            enter_ms: None,
                            capture: Some((&capture, rect)),
                        }),
                    )
                });
                capture.into_inner()
            });
        }
        self.slots
    }
}

/// Per-readout motion applied to the slots of each native taskbar layout.
#[derive(Clone, Copy)]
pub(crate) struct TaskbarReadoutMotion<'a> {
    alpha: f32,
    dy: f32,
    enter_ms: Option<f32>,
    capture: Option<(&'a std::cell::RefCell<Bones>, Rect)>,
}

impl TaskbarReadoutMotion<'_> {
    pub(crate) fn chrome(self, p: &Painter, rect: Rect) -> Option<crate::painter::OpacityGuard> {
        let (alpha, _) = entrance(self.enter_ms, 0, 160.0);
        p.push_opacity(rect, alpha * self.alpha)
    }

    pub(crate) fn draw(self, p: &Painter, index: usize, slot: Rect) -> ReadoutGuard {
        if let Some((capture, rect)) = self.capture
            && let Some(piece) = slot.intersect(rect)
            && let Some(bone) = capture.borrow_mut().get_mut(index)
        {
            let h = (piece.h * 0.44).clamp(4.0, 9.0).min(piece.h);
            let w = (piece.w * 0.70).min(64.0);
            *bone = Bone {
                rect: Rect::new(
                    piece.x - rect.x + (piece.w - w) * 0.5,
                    piece.y - rect.y + (piece.h - h) * 0.5,
                    w,
                    h,
                ),
                alpha: 1.0,
            };
        }
        let (alpha, dy) = entrance(self.enter_ms, index, 220.0);
        let alpha = (alpha * self.alpha).clamp(0.0, 1.0);
        let bounds = Rect::new(slot.x, slot.y - 8.0, slot.w, slot.h + 16.0);
        let layer = p.push_opacity(bounds, alpha);
        let translated = p.translate_y(self.dy + dy);
        ReadoutGuard {
            _translated: translated,
            _layer: layer,
        }
    }
}

/// Restores the transform before compositing the opacity layer (field drop order).
#[must_use]
pub(crate) struct ReadoutGuard {
    _translated: Option<crate::painter::TranslationGuard>,
    _layer: Option<crate::painter::OpacityGuard>,
}

fn entrance(ms: Option<f32>, index: usize, duration: f32) -> (f32, f32) {
    let Some(ms) = ms else { return (1.0, 0.0) };
    let p = 1.0 - (1.0 - step(ms, index as f32 * 28.0, duration)).powi(3);
    (p, 6.0 * (1.0 - p))
}

pub(super) fn taskbar_clear_color(dark: bool) -> D2D1_COLOR_F {
    let v = if dark { 0.11 } else { 0.953 };
    D2D1_COLOR_F {
        r: v,
        g: v,
        b: v,
        a: 1.0,
    }
}

fn active(now: Instant, start: Instant, motion: Motion) -> bool {
    now < start + Duration::from_millis(motion.duration())
}
fn since(now: Instant, start: Instant) -> f32 {
    now.saturating_duration_since(start).as_secs_f32() * 1000.0
}
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn step(ms: f32, start: f32, duration: f32) -> f32 {
    ((ms - start) / duration).clamp(0.0, 1.0)
}
fn ease(p: f32) -> f32 {
    p * p * (3.0 - 2.0 * p)
}
fn color(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: mix(a.r, b.r, t),
        g: mix(a.g, b.g, t),
        b: mix(a.b, b.b, t),
        a: mix(a.a, b.a, t),
    }
}
fn rectangle(a: Rect, b: Rect, t: f32) -> Rect {
    Rect::new(
        mix(a.x, b.x, t),
        mix(a.y, b.y, t),
        mix(a.w, b.w, t),
        mix(a.h, b.h, t),
    )
}

fn single<T: Copy>(face: T, alpha: f32, dy: f32) -> Stack<T> {
    [
        Some(Layer {
            face,
            alpha,
            dy,
            enter_ms: None,
        }),
        None,
        None,
    ]
}

fn dissolve<T: Copy>(mut old: Stack<T>, to: T, p: f32) -> Stack<T> {
    if p == 0.0 {
        return old;
    }
    if let Some(i) = old.iter().position(Option::is_none) {
        old[i] = Some(Layer {
            face: to,
            alpha: p,
            dy: 0.0,
            enter_ms: None,
        });
    } else {
        let weakest = old
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.unwrap().alpha.total_cmp(&b.unwrap().alpha))
            .unwrap()
            .0;
        old[weakest..].rotate_left(1);
        old[LAYERS - 1] = Some(Layer {
            face: to,
            alpha: p,
            dy: 0.0,
            enter_ms: None,
        });
    }
    old
}

fn exchange<T: Copy>(
    old: Stack<T>,
    to: T,
    ms: f32,
    out: f32,
    enter: f32,
    duration: f32,
) -> Stack<T> {
    let exit = ease(step(ms, 0.0, out));
    let enter_ms = ms - enter;
    let enter = 1.0 - (1.0 - step(enter_ms, 0.0, duration)).powi(3);
    if exit < 1.0 {
        old.map(|l| {
            l.map(|mut l| {
                l.alpha *= 1.0 - exit;
                l.dy -= 4.0 * exit;
                l
            })
        })
    } else if enter > 0.0 {
        [
            Some(Layer {
                face: to,
                alpha: 1.0,
                dy: 0.0,
                enter_ms: Some(enter_ms),
            }),
            None,
            None,
        ]
    } else {
        [None; LAYERS]
    }
}

fn curtain(kind: Motion, theme: Theme, (w, h): (f32, f32), ms: f32, start: f32) -> Cover {
    let count = if kind == Motion::Fluent { 4 } else { 5 };
    let mut c = Cover {
        alpha: 1.0,
        ..Cover::default()
    };
    for (i, part) in c.parts.iter_mut().take(count).enumerate() {
        let lag = i as f32 * 14.0;
        let close = ease(step(ms, start + lag, 220.0 - start));
        let opening = ease(step(ms, 426.0 + lag, 265.0));
        let visible = close * (1.0 - opening);
        if visible <= 0.0 {
            continue;
        }
        *part = if kind == Motion::Fluent {
            let (cw, ch) = (w * 0.5, h * 0.5);
            let x = if i % 2 == 0 {
                cw * (1.0 - close)
            } else {
                cw + cw * opening
            };
            let y = if i < 2 {
                ch * (1.0 - close)
            } else {
                ch + ch * opening
            };
            (
                Rect::new(x, y, cw * visible, ch * visible),
                color(theme.accent, theme.accent_inv, [0.30, 0.18, 0.09, 0.0][i]),
            )
        } else {
            (
                Rect::new(
                    w * i as f32 / 5.0,
                    h * (1.0 - close) * (1.0 - opening),
                    w / 5.0 + 0.3,
                    h * visible,
                ),
                if i == 2 {
                    theme.accent
                } else {
                    color(theme.ink, theme.accent, 0.13 + 0.07 * i as f32)
                },
            )
        };
    }
    c
}

fn fade_bones(bones: &mut Bones, p: f32) {
    for b in bones {
        b.alpha *= p;
    }
}

fn morph_bones(old: Bones, from: Bones, to: Bones, ms: f32) -> Bones {
    std::array::from_fn(|i| {
        let lag = i as f32 * 8.0;
        let a = if old[i].alpha > 0.0 {
            old[i]
        } else {
            Bone {
                alpha: 0.0,
                ..from[i]
            }
        };
        let b = to[i];
        let travel = ease(step(ms, 90.0 + lag, 340.0));
        let fade = 1.0 - ease(step(ms, 430.0 + lag, 175.0));
        let presence = mix(from[i].alpha.max(a.alpha), b.alpha, travel);
        let rect = if b.alpha == 0.0 {
            a.rect
        } else if a.rect.w == 0.0 {
            b.rect
        } else {
            rectangle(a.rect, b.rect, travel)
        };
        Bone {
            rect,
            alpha: mix(a.alpha, presence, ease(step(ms, lag, 90.0))) * fade,
        }
    })
}

fn paint_bones(p: &Painter, shell: Rect, bones: Bones, ink: D2D1_COLOR_F) {
    for b in bones {
        if b.alpha <= 0.0 {
            continue;
        }
        p.fill_rounded_rect(
            Rect::new(shell.x + b.rect.x, shell.y + b.rect.y, b.rect.w, b.rect.h),
            3.0,
            &D2D1_COLOR_F {
                a: 0.34 * b.alpha,
                ..ink
            },
        );
    }
}

fn pill_blocks(face: PillFace) -> Bones {
    let (w, h) = face.size;
    let mut blocks = Bones::default();
    let n = face
        .cfg
        .metric_order
        .as_slice()
        .iter()
        .filter(|m| face.cfg.metrics.has(m.bit()))
        .count()
        .max(1);
    let mut put = |i, x, y, w, h| {
        blocks[i] = Bone {
            rect: Rect::new(x, y, w, h),
            alpha: 1.0,
        }
    };
    match face.cfg.style {
        PillStyle::Compact | PillStyle::Micro => {
            let cell = (w - 50.0) / n as f32;
            put(0, 9.0, h * 0.5 - 4.0, 13.0, 8.0);
            for i in 0..n {
                put(
                    i + 1,
                    28.0 + i as f32 * cell,
                    h * 0.5 - 4.0,
                    cell * 0.68,
                    8.0,
                );
            }
        }
        PillStyle::Card if face.theme.style() == ThemeStyle::Fluent => {
            put(0, 14.0, 17.0, 76.0, 8.0);
            let cell = (h - 46.0) / n as f32;
            for i in 0..n {
                put(i + 1, 16.0, 38.0 + (i as f32 + 0.45) * cell, w - 36.0, 7.0);
            }
        }
        PillStyle::Card | PillStyle::Ring => {
            put(0, 15.0, 15.0, 58.0, 8.0);
            put(1, 15.0, 34.0, 72.0, 15.0);
            let row = (h - 62.0) / n.div_ceil(2) as f32;
            for i in 0..n {
                put(
                    i + 2,
                    15.0 + (i % 2) as f32 * w * 0.48,
                    55.0 + (i / 2) as f32 * row,
                    w * 0.31,
                    7.0,
                );
            }
        }
    }
    blocks
}

#[cfg(all(
    test,
    feature = "theme-paper",
    feature = "theme-neutral",
    feature = "theme-fluent"
))]
pub(crate) fn audit_floating_frame(
    p: &Painter,
    tr: PillTransition,
    now: Instant,
    area: Rect,
    metrics: PillMetrics,
    text: &mut String,
) {
    let anchor = PillAnchor {
        right: true,
        bottom: true,
    };
    // Translations in world coordinates keep the tested anchor identical to the HWND path.
    let _offset = p.translate(area.x, area.y);
    tr.paint(p, now, (area.w, area.h), anchor, metrics, 23.0, 61.0, text);
}

#[cfg(all(
    test,
    feature = "theme-paper",
    feature = "theme-neutral",
    feature = "theme-fluent"
))]
pub(crate) fn audit_taskbar_frame(
    p: &Painter,
    (face, tr): (TaskbarFace, Option<TaskbarTransition>),
    now: Instant,
    area: Rect,
    cfg: &TaskbarDisplayConfig,
    metrics: PillMetrics,
    text: &mut String,
) {
    p.fill_rect(
        area,
        &tr.map_or_else(|| taskbar_clear_color(face.dark), |t| t.clear_color(now)),
    );
    if let Some(tr) = tr {
        tr.paint(
            p,
            now,
            area,
            cfg,
            metrics,
            23.0,
            61.0,
            text,
            &mut TaskbarLayoutCache::default(),
        );
    } else {
        draw_native_taskbar_face(p, face, area, cfg, metrics, 23.0, 61.0, text, false, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(theme: Theme, style: PillStyle) -> PillFace {
        PillFace::new(
            theme,
            PillDisplayConfig {
                style,
                ..Default::default()
            },
            true,
            true,
        )
    }

    #[test]
    fn shape_waits_for_outro_then_morphs_around_the_fixed_corner() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let a = face(Theme::light(), PillStyle::Micro);
        let b = face(Theme::light(), PillStyle::Card);
        let tr = PillTransition::new(a, b, None, now, Duration::ZERO);
        let anchor = PillAnchor {
            right: true,
            bottom: true,
        };
        let canvas = tr.canvas_size();
        assert!(canvas.0 >= a.size.0 && canvas.0 >= b.size.0);
        assert!(canvas.1 >= a.size.1 && canvas.1 >= b.size.1);
        assert_eq!(tr.shell_geometry(at(90)).0, a.size);
        assert_eq!(tr.shell_geometry(at(430)).0, b.size);
        for ms in [0, 90, 250, 430, 619, 620] {
            let r = anchor.place(canvas, tr.shell_geometry(at(ms)).0);
            assert!((r.x + r.w - canvas.0).abs() < 0.01);
            assert!((r.y + r.h - canvas.1).abs() < 0.01);
        }
        let mid = tr.frame(at(250));
        assert!(mid.faces.iter().all(Option::is_none));
        assert!(tr.is_active(at(619)) && !tr.is_active(at(620)));
        let end = tr.frame(at(620));
        assert_eq!(end.faces[0].unwrap().alpha, 1.0);
        assert_eq!(end.shell.size, b.size);
        let reverse = PillTransition::new(b, a, Some((tr, at(250))), at(360), Duration::ZERO);
        assert_eq!(reverse.shell_geometry(at(360)).0, mid.shell.size);
        assert!(reverse.frame(at(360)).faces.iter().all(Option::is_none));
        assert_eq!(reverse.canvas_size(), canvas);
    }

    #[test]
    fn color_changes_finish_in_160ms_without_cover() {
        let now = Instant::now();
        let a = face(Theme::light(), PillStyle::Compact);
        let b = face(Theme::dark(), PillStyle::Compact);
        let tr = PillTransition::new(a, b, None, now, Duration::ZERO);
        let f = tr.frame(now + Duration::from_millis(80));
        assert_eq!(tr.motion, Motion::Color);
        assert_eq!(f.shell.size, a.size);
        assert_eq!(f.faces.iter().flatten().count(), 2);
        assert_eq!(f.cover.alpha, 0.0);
        assert!(tr.is_active(now + Duration::from_millis(159)));
        assert!(!tr.is_active(now + Duration::from_millis(160)));
    }

    #[cfg(all(
        feature = "theme-fluent",
        feature = "theme-neutral",
        feature = "theme-paper"
    ))]
    #[test]
    fn curtains_are_closed_before_replacing_the_face_and_start_in_sequence() {
        let now = Instant::now();
        let delay = Duration::from_millis(300);
        let task_lag = Duration::from_millis(60);
        let theme = |id| {
            Theme::with_theme_custom_accent(id, ThemeMode::Light, Theme::light().accent_color, None)
        };
        let a = face(theme(ThemeId::Neutral), PillStyle::Card);
        for (id, count) in [(ThemeId::Fluent, 4), (ThemeId::VeltPaper, 5)] {
            let b = face(theme(id), PillStyle::Card);
            let mut p = PillTransition::new(a, b, None, now, delay);
            let mut t = TaskbarTransition::new(
                TaskbarFace {
                    theme: a.theme,
                    dark: false,
                },
                TaskbarFace {
                    theme: b.theme,
                    dark: false,
                },
                None,
                now + delay + task_lag,
            );
            let at = |ms| now + delay + Duration::from_millis(ms);
            assert!(!p.is_running(now) && !t.is_running(now));
            assert!(p.is_running(at(0)) && !t.is_running(at(59)) && t.is_running(at(60)));
            let frame = p.frame(at(276));
            assert!(frame.faces.iter().all(Option::is_none));
            assert_eq!(
                frame.cover.parts.iter().filter(|(r, _)| r.w > 0.0).count(),
                count
            );
            let (w, h) = frame.shell.size;
            for y in [0.01, h * 0.48, h * 0.52, h - 0.01] {
                for x in [0.01, w * 0.19, w * 0.48, w * 0.52, w * 0.79, w - 0.01] {
                    assert!(frame.cover.parts.iter().any(|(r, _)| r.contains(x, y)));
                }
            }
            assert!(p.is_active(at(849)) && !p.is_active(at(850)));
            assert!(!t.is_active(at(910)));
            p.start_without_curtain(now);
            t.start_without_curtain(now);
            assert!(p.is_running(now));
            assert!(t.is_running(now + task_lag));
        }
    }

    #[cfg(all(feature = "theme-fluent", feature = "theme-neutral"))]
    #[test]
    fn taskbar_reversal_preserves_the_last_rendered_skeleton() {
        let now = Instant::now();
        let t = |id| TaskbarFace {
            theme: Theme::for_theme(id, ThemeMode::Light, Theme::light().accent_color, None),
            dark: false,
        };
        let (a, b) = (t(ThemeId::Fluent), t(ThemeId::Neutral));
        let mut slots = [Bones::default(); 2];
        slots[0][0] = Bone {
            rect: Rect::new(12.0, 0.0, 20.0, 8.0),
            alpha: 1.0,
        };
        slots[1][0] = Bone {
            rect: Rect::new(44.0, 12.0, 40.0, 8.0),
            alpha: 1.0,
        };
        let tr = TaskbarTransition::new(a, b, None, now);
        let mid = tr.frame(now + Duration::from_millis(260), slots);
        let x = mid.bones[0].rect.x;
        assert!(x > 12.0 && x < 44.0);
        assert!(mid.bones[0].alpha > 0.0);
        assert!(tr.is_active(now + Duration::from_millis(749)));
        let done = now + Duration::from_millis(750);
        assert!(!tr.is_active(done));
        assert_eq!(
            tr.frame(done, slots).faces[0].unwrap().face.theme.id,
            b.theme.id
        );
        let start = now + Duration::from_millis(400);
        let reverse = TaskbarTransition::new(b, a, Some(mid), start);
        let first = reverse.frame(start, slots);
        assert_eq!(first.bones[0].rect.x, x);
        assert_eq!(first.bones[0].alpha, mid.bones[0].alpha);
        assert!(first.faces.iter().all(Option::is_none));
    }
}
