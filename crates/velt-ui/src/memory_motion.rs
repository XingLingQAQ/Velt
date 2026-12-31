//! Paper memory grid. Motion follows elapsed time, never synthetic reclaim estimates.
use crate::motion::Ease;
use std::{sync::LazyLock, time::Instant};

pub(crate) const COLS: usize = 32;
pub(crate) const ROWS: usize = 14;
const COUNT: usize = COLS * ROWS;
const SCAN: f32 = 1.12;
const BUTTON: f32 = 1.30;
const RUN: f32 = 1.42;
const HOLD: f32 = 2.18;
const SWEEP: f32 = 0.42;
const LABEL: f32 = 0.24;

// Memory.tsx, seed 41. Only the order is dithered: each measured cell is
// counted exactly once and keeps its position through every sample/resize.
static RANK: LazyLock<[usize; COUNT]> = LazyLock::new(|| {
    let mut seed = 41u32;
    let mut order: [(u64, usize); COUNT] = std::array::from_fn(|i| {
        seed = seed.wrapping_add(0x6d2b79f5);
        let mut t = (seed ^ (seed >> 15)).wrapping_mul(seed | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        let jitter = t ^ (t >> 14);
        (((i as u64) << 32) + 92 * u64::from(jitter), i)
    });
    order.sort_unstable();
    let mut rank = [0; COUNT];
    for (n, (_, i)) in order.into_iter().enumerate() {
        rank[i] = n;
    }
    rank
});

pub(crate) fn used_cells(used: u64, total: u64) -> usize {
    (used.min(total) as f64 * COUNT as f64 / total.max(1) as f64).round() as usize
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Phase {
    #[default]
    Idle,
    Running,
    Done,
}

pub(crate) struct MemoryMotion {
    pub phase: Phase,
    pub previous: Phase,
    pub freed: u64,
    started: Option<Instant>,
    received: Option<f32>,
    elapsed: f32,
    // Indexed by physical cell, not rank. A retarget starts at the last visible blend.
    from: [f32; COUNT],
    target: Option<usize>,
    mix: [f32; COLS],
    sample_start: Option<Instant>,
    hover_from: [f32; 3],
    pub hover: [f32; 3],
    hover_to: [f32; 3],
    hover_start: Option<Instant>,
    pub log_progress: f32,
}

impl Default for MemoryMotion {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            previous: Phase::Idle,
            freed: 0,
            started: None,
            received: None,
            elapsed: LABEL,
            from: [0.; COUNT],
            target: None,
            mix: [1.; COLS],
            sample_start: None,
            hover_from: [0.; 3],
            hover: [0.; 3],
            hover_to: [0.; 3],
            hover_start: None,
            log_progress: 1.,
        }
    }
}

impl MemoryMotion {
    pub fn busy(&self) -> bool {
        self.phase == Phase::Running
    }
    pub fn scan(&self) -> (f32, f32) {
        if !self.busy() {
            return (0., 0.);
        }
        let x = (self.elapsed / SCAN).min(1.);
        (x, (x / 0.06).min((1. - x) / 0.08).clamp(0., 1.))
    }
    pub fn sheen(&self) -> f32 {
        (self.elapsed / BUTTON).min(1.)
    }
    pub fn label(&self) -> f32 {
        Ease::paper(self.elapsed / LABEL)
    }
    pub fn occupancy(&self, i: usize) -> f32 {
        let end = f32::from(RANK[i] < self.target.unwrap_or(0));
        self.from[i] + (end - self.from[i]) * self.mix[i / ROWS]
    }
    fn retarget(&mut self, used: usize, animate: bool) {
        if animate && self.target.is_some() {
            for i in 0..COUNT {
                self.from[i] = self.occupancy(i);
            }
            self.mix.fill(0.);
        } else {
            self.mix.fill(1.);
        }
        self.target = Some(used);
    }
    pub fn observe(&mut self, now: Instant, used: usize, animate: bool) {
        if self.busy() || self.target == Some(used) {
            return;
        }
        let animate = animate && self.target.is_some();
        self.retarget(used, animate);
        self.sample_start = animate.then_some(now);
    }
    pub fn highlight(&mut self, now: Instant, group: Option<usize>, animate: bool) {
        let mut next = [0.; 3];
        if let Some(i) = group {
            next[i] = 1.;
        }
        if self.hover_to == next && animate {
            return;
        }
        self.hover_from = self.hover;
        self.hover_to = next;
        self.hover_start = animate.then_some(now);
        if !animate {
            self.hover = next;
        }
    }
    fn change(&mut self, next: Phase, now: Instant, animate: bool) {
        self.previous = self.phase;
        self.phase = next;
        self.started = Some(now);
        self.elapsed = if animate { 0. } else { LABEL };
    }
    pub fn start(&mut self, now: Instant, used: usize, animate: bool) {
        self.change(Phase::Running, now, animate);
        self.received = None;
        self.log_progress = 1.;
        self.sample_start = None;
        self.retarget(used, false);
        self.highlight(now, None, animate);
        if !animate {
            self.elapsed = RUN;
        }
    }
    pub fn cancel(&mut self, now: Instant, animate: bool) {
        // If a failure arrives before the first frame, don't animate a fully
        // visible "Cleaning" label into existence just to dismiss it again.
        let visible = self.busy() && self.elapsed >= LABEL;
        self.change(Phase::Idle, now, animate && visible);
        self.received = None;
        self.log_progress = 1.;
        self.mix.fill(1.);
    }
    pub fn finish(&mut self, now: Instant, used: usize, freed: u64, animate: bool) {
        // Widget-triggered cleanup can arrive without a local button press.
        if !self.busy() {
            self.start(now, self.target.unwrap_or(used), animate);
        }
        let elapsed = now
            .saturating_duration_since(self.started.unwrap_or(now))
            .as_secs_f32();
        self.received = Some(elapsed);
        self.freed = freed;
        self.log_progress = if animate { 0. } else { 1. };
        self.retarget(used, animate);
        self.tick(now, animate);
    }
    pub fn pending(&self) -> bool {
        (match self.phase {
            Phase::Running => self.elapsed < RUN || self.received.is_some(),
            Phase::Done => true,
            Phase::Idle => self.elapsed < LABEL,
        }) || self.hover_start.is_some()
            || self.sample_start.is_some()
    }
    /// A late report has its own minimum blend time. Neither a slow collector
    /// nor a stalled paint can jump from the old grid straight to success.
    pub fn tick(&mut self, now: Instant, animate: bool) -> bool {
        if !self.pending() {
            return false;
        }
        let age = |t: Instant| now.saturating_duration_since(t).as_secs_f32();
        let prev = self.elapsed;
        let mut dirty = false;
        if let Some(t) = self.started {
            self.elapsed = age(t);
            if !animate {
                self.elapsed = self.elapsed.max(if self.busy() { RUN } else { LABEL });
            }
            dirty |= prev < LABEL && self.elapsed != prev;
            match self.phase {
                Phase::Running => {
                    dirty |= prev < RUN;
                    if let Some(received) = self.received {
                        let since = (self.elapsed - received).max(0.);
                        self.log_progress = if animate {
                            Ease::paper(since / 0.3)
                        } else {
                            1.
                        };
                        for (col, blend) in self.mix.iter_mut().enumerate() {
                            let delay = (0.06 + col as f32 * 0.030).max(received);
                            *blend = Ease::sweep((self.elapsed - delay) / SWEEP);
                        }
                        dirty = true;
                        if !animate || (self.elapsed >= RUN && since >= SWEEP) {
                            self.mix.fill(1.);
                            self.log_progress = 1.;
                            self.received = None;
                            self.change(Phase::Done, now, animate);
                        }
                    }
                }
                Phase::Done if self.elapsed >= HOLD => {
                    self.change(Phase::Idle, now, animate);
                    dirty = true;
                }
                _ => {}
            }
        }
        if let Some(t) = self.hover_start {
            let p = if animate {
                Ease::standard(age(t) / 0.2)
            } else {
                1.
            };
            for i in 0..3 {
                self.hover[i] = self.hover_from[i] + (self.hover_to[i] - self.hover_from[i]) * p;
            }
            if p >= 1. {
                self.hover = self.hover_to;
                self.hover_start = None;
            }
            dirty = true;
        }
        if let Some(t) = self.sample_start {
            let p = if animate {
                Ease::standard(age(t) / 0.2)
            } else {
                1.
            };
            self.mix.fill(p);
            if p >= 1. {
                self.sample_start = None;
            }
            dirty = true;
        }
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn measured_grid_keeps_totals_and_retargets_without_popping() {
        assert_eq!(used_cells(0, 0), 0);
        assert_eq!(used_cells(17, 16), COUNT);
        assert_eq!(used_cells(8, 16), COUNT / 2);
        let now = Instant::now();
        let mut m = MemoryMotion::default();
        m.observe(now, COUNT / 2, true);
        assert!(!m.pending());
        let count = |m: &MemoryMotion| (0..COUNT).map(|i| m.occupancy(i)).sum::<f32>();
        assert_eq!(count(&m), 224.);
        assert!((0..224).any(|i| m.occupancy(i) == 0.));
        m.observe(now, 100, true);
        assert!(m.tick(now + Duration::from_millis(100), true));
        let mid = count(&m);
        assert!((100.0..224.0).contains(&mid));
        m.observe(now + Duration::from_millis(100), 300, true);
        assert_eq!(count(&m), mid);
        m.tick(now + Duration::from_millis(301), true);
        assert_eq!(count(&m), 300.);
        assert!(!m.pending());
    }

    #[test]
    fn early_report_follows_columns_and_parks_after_success() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut m = MemoryMotion::default();
        m.start(now, COUNT, true);
        m.finish(at(20), 0, 1024, true);
        assert_eq!(m.log_progress, 0.);
        m.tick(at(55), true);
        assert_eq!(m.occupancy(0), 1.);
        m.tick(at(175), true);
        assert!((0.0..1.).contains(&m.occupancy(0)));
        assert_eq!(m.occupancy(ROWS * 4), 1.);
        m.tick(at(560), true);
        assert_eq!(m.occupancy(0), 0.);
        assert_eq!(m.occupancy(COUNT - 1), 1.);
        assert_eq!(m.scan(), (0.5, 1.));
        assert_eq!(m.log_progress, 1.);
        m.tick(at(1120), true);
        assert_eq!(m.scan().1, 0.);
        assert!(m.sheen() < 1.);
        m.tick(at(1419), true);
        assert!(m.busy());
        assert_eq!(m.sheen(), 1.);
        m.tick(at(1420), true);
        assert_eq!(
            (m.previous, m.phase, m.freed),
            (Phase::Running, Phase::Done, 1024)
        );
        assert_eq!(m.label(), 0.);
        m.tick(at(1670), true);
        assert!(!m.tick(at(3500), true));
        assert!(m.tick(at(3601), true));
        assert_eq!(m.phase, Phase::Idle);
        m.tick(at(3850), true);
        assert!(!m.pending());
    }

    #[test]
    fn slow_report_wakes_grid_and_failure_never_shows_success() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut m = MemoryMotion::default();
        m.start(now, COUNT, true);
        m.observe(at(500), 0, true);
        m.tick(at(2000), true);
        assert!(m.busy() && !m.pending());
        assert_eq!(m.occupancy(0), 1.);
        m.finish(at(3000), 0, 0, true);
        assert!(m.pending() && m.busy());
        assert_eq!(m.occupancy(0), 1.);
        m.tick(at(3210), true);
        assert!(m.occupancy(0) > 0. && m.occupancy(0) < 1.);
        m.tick(at(3421), true);
        assert_eq!(m.phase, Phase::Done);
        assert_eq!(m.freed, 0);
        m.start(at(4000), 200, true);
        m.cancel(at(4010), true);
        assert_eq!(m.label(), 1.);
        assert_eq!(m.phase, Phase::Idle);
        m.start(at(4030), 200, true);
        m.tick(at(4300), true);
        m.cancel(at(4310), true);
        assert_eq!(m.label(), 0.);
        assert_eq!((m.previous, m.phase), (Phase::Running, Phase::Idle));
        m.tick(at(4560), true);
        assert!(!m.pending());
        m.start(at(4570), 200, false);
        assert!(m.busy() && !m.pending());
        m.finish(at(4600), 100, 0, false);
        assert_eq!(m.phase, Phase::Done);
        assert_eq!(m.label(), 1.);
        m.tick(at(7000), false);
        assert!(!m.pending());
    }

    #[test]
    fn hover_reverses_from_current_position() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut m = MemoryMotion::default();
        m.highlight(now, Some(0), true);
        m.tick(at(80), true);
        let h = m.hover;
        assert!(h[0] > 0. && h[0] < 1.);
        m.highlight(at(80), Some(1), true);
        assert_eq!(m.hover, h);
        m.tick(at(120), true);
        assert!(m.hover[0] < h[0] && m.hover[1] > 0.);
        m.tick(at(300), true);
        assert_eq!(m.hover, [0., 1., 0.]);
        assert!(!m.pending());
    }
}
