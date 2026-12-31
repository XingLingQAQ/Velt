//! Deadline-based UI motion. Sampling never depends on the repaint rate.

use std::time::{Duration, Instant};

use crate::theme::ThemeStyle;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Ease([f32; 4]);

impl Ease {
    pub const fn for_style(style: ThemeStyle) -> Self {
        match style {
            ThemeStyle::Neutral => Self([0.16, 1.0, 0.3, 1.0]),
            ThemeStyle::Paper | ThemeStyle::Fluent => Self([0.1, 0.9, 0.2, 1.0]),
        }
    }

    pub(crate) fn paper(x: f32) -> f32 {
        Self([0.2, 0.8, 0.2, 1.0]).sample(x)
    }

    pub const SWEEP: Self = Self([0.3, 0.8, 0.3, 1.]);
    pub(crate) fn sweep(x: f32) -> f32 {
        Self::SWEEP.sample(x)
    }
    pub(crate) fn standard(x: f32) -> f32 {
        Self([0.4, 0., 0.2, 1.]).sample(x)
    }

    fn sample(self, x: f32) -> f32 {
        if x <= 0.0 || x >= 1.0 {
            return x.clamp(0., 1.);
        }
        let [x1, y1, x2, y2] = self.0;
        let bez = |t: f32, a: f32, b: f32| {
            let u = 1.0 - t;
            3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
        };
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..12 {
            let mid = (lo + hi) * 0.5;
            if bez(mid, x1, x2) < x {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        bez((lo + hi) * 0.5, y1, y2)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    ease: Ease,
}

impl Tween {
    pub fn new(from: f32, to: f32, now: Instant, duration: Duration, ease: Ease) -> Self {
        Self {
            from,
            to,
            start: now,
            duration,
            ease,
        }
    }

    pub fn value(self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration || self.from == self.to {
            return self.to;
        }
        if elapsed.is_zero() {
            return self.from;
        }
        let progress = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        self.from + (self.to - self.from) * self.ease.sample(progress)
    }

    pub fn is_running(self, now: Instant) -> bool {
        self.from != self.to && now.saturating_duration_since(self.start) < self.duration
    }

    pub fn retarget(&mut self, to: f32, now: Instant, duration: Duration, ease: Ease) {
        if self.to != to {
            *self = Self::new(self.value(now), to, now, duration, ease);
        }
    }

    pub fn finish(&mut self) {
        self.from = self.to;
        self.duration = Duration::ZERO;
    }
}

/// Paper's near-critically damped SNAP spring. Use the closed-form critical
/// response so a slow frame or rapid reversal cannot overshoot the strip.
#[derive(Default)]
pub(crate) struct Spring(f32);

#[derive(Default)]
pub(crate) struct Selection {
    position: Option<f32>,
    target: Option<f32>,
    spring: Spring,
    pub last_frame: u64,
}
impl Selection {
    pub fn pending(&self) -> bool {
        self.position != self.target
    }
    pub fn tick(&mut self, dt: f32) -> bool {
        if let Some(target) = self.target {
            let old = self.position;
            self.spring.advance(&mut self.position, target, dt, 0.001);
            return old != self.position;
        }
        false
    }
    pub fn select(&mut self, index: Option<usize>, animate: bool) -> Option<f32> {
        self.target = index.map(|v| v as f32);
        if self.position.is_none() || index.is_none() || !animate {
            self.position = self.target;
            self.spring = Spring::default();
        }
        self.position
    }
}

#[test]
fn selection_reverses_and_custom_removes_the_thumb() {
    let mut s = Selection::default();
    assert_eq!(s.select(Some(0), true), Some(0.));
    assert_eq!(s.select(Some(2), true), Some(0.));
    assert!(s.pending() && s.tick(0.08));
    let mid = s.position.unwrap();
    assert!(mid > 0. && mid < 2.);
    assert_eq!(s.select(Some(0), true), Some(mid));
    assert!(s.tick(0.04) && s.position.unwrap() < mid);
    assert_eq!(s.select(None, true), None);
    assert!(!s.pending());
}

impl Spring {
    pub fn advance(
        &mut self,
        position: &mut Option<f32>,
        target: f32,
        dt: f32,
        tolerance: f32,
    ) -> bool {
        let Some(x) = position else {
            self.0 = 0.;
            return false;
        };
        let delta = *x - target;
        if delta.abs() <= tolerance || dt >= 1. {
            *x = target;
            self.0 = 0.;
            return false;
        }
        let omega = 24.;
        let decay = (-omega * dt).exp();
        let velocity = if self.0 * delta > 0. { 0. } else { self.0 };
        let change = (velocity + omega * delta) * dt;
        let next = (delta + change) * decay;
        if next * delta <= 0. || next.abs() <= tolerance {
            *x = target;
            self.0 = 0.;
            return false;
        }
        *x = target + next;
        self.0 = (velocity - omega * change) * decay;
        true
    }
}

#[derive(Default)]
pub(crate) struct Gliders {
    pub nav: [Spring; 2],
    pub filters: [Spring; 2],
    pub performance: [Spring; 2],
    pub services: [Spring; 2],
    pub settings: Spring,
    pub metric: Spring,
}

/// Paper's four-bar brand glyph. Samples drive its rhythm, not the paint loop.
/// The crest is decorative: metric values and their colors live in the cards.
pub(crate) struct PaperMark {
    from: [f32; 4],
    current: [f32; 4],
    target: [f32; 4],
    start: Instant,
    last_sample: Option<u64>,
    phase: usize,
}

impl Default for PaperMark {
    fn default() -> Self {
        Self {
            // Arm the reveal on the first caption paint, never at construction.
            from: [0.16; 4],
            current: [0.16; 4],
            target: [0.16; 4],
            start: Instant::now(),
            last_sample: None,
            phase: 0,
        }
    }
}

impl PaperMark {
    const STILL: [f32; 4] = [0.34, 1., 0.63, 0.27];
    const PATH: [usize; 6] = [0, 1, 2, 3, 2, 1];

    fn levels(s: &velt_core::SystemSummary) -> [f32; 4] {
        // Mark.tsx uses percentages, fraction of physical memory, and MiB/s.
        let channels = [
            s.cpu_rate().unwrap_or_default().max(0.) / 60.,
            s.memory_used_bytes.min(s.memory_total_bytes) as f32
                / s.memory_total_bytes.max(1) as f32,
            s.widget_gpu_rate().unwrap_or_default().max(0.) / 60.,
            if s.disk_throughput_available {
                (s.disk_total_bytes_per_sec as f32 / (60. * 1048576.)).sqrt()
            } else {
                0.
            },
        ];
        let peak = channels.into_iter().fold(0., f32::max);
        if peak == 0. {
            return Self::STILL;
        }
        channels.map(|v| 0.2 + 0.8 * (v / peak.max(0.01)))
    }

    pub fn update(
        &mut self,
        sample: Option<(u64, &velt_core::SystemSummary)>,
        animate: bool,
        now: Instant,
    ) {
        let sample = sample.filter(|(_, s)| !s.telemetry_pending);
        let stamp = sample.map(|(ms, _)| ms);
        if animate && stamp.is_some() && stamp == self.last_sample {
            return;
        }
        let mut next = sample.map_or(Self::STILL, |(_, s)| Self::levels(s));
        if animate && sample.is_some() {
            // Start on the actual leader, then carry the crest back and forth.
            // Even with a saturated CPU or absent GPU, every bar has a turn.
            self.phase = if self.last_sample.is_none() {
                let peak = next.into_iter().fold(0., f32::max);
                next.iter().position(|&v| v == peak).unwrap_or(1)
            } else {
                (self.phase + 1) % Self::PATH.len()
            };
            let crest = Self::PATH[self.phase];
            for (i, h) in next.iter_mut().enumerate() {
                *h = match i.abs_diff(crest) {
                    0 => 1.,
                    1 => 0.31 + 0.42 * *h,
                    _ => 0.12 + 0.42 * *h,
                };
            }
        }
        self.last_sample = stamp;
        if self.target != next {
            self.from = self.current;
            self.start = now;
            self.target = next;
        }
        if !animate {
            self.settle();
        }
    }

    pub fn settle(&mut self) {
        self.from = self.target;
        self.current = self.target;
    }

    pub fn bars(&self) -> impl Iterator<Item = (f32, f32)> {
        // Crossfade only around a height crossing. Independent color tweens can
        // otherwise leave a shorter bar blue when a new sample interrupts a leg.
        let peak = self.current.into_iter().fold(0., f32::max);
        let weights = self.current.map(|h| {
            let t = (1. - (peak - h) / 0.22).max(0.);
            t * t * (3. - 2. * t)
        });
        let sum = weights.iter().sum::<f32>();
        self.current.into_iter().zip(weights.map(|w| w / sum))
    }

    pub fn pending(&self) -> bool {
        self.current != self.target
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if !self.pending() {
            return false;
        }
        let prev = self.current;
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let t = Ease([0.3, 0.35, 0.2, 1.]).sample(elapsed / 0.9);
        self.current = if t >= 1. {
            self.target
        } else {
            std::array::from_fn(|i| self.from[i] + (self.target[i] - self.from[i]) * t)
        };
        self.current != prev
    }
}

pub(crate) const fn motion_enabled_by_default() -> bool {
    // Velt UI motion stays enabled independently of Windows client-area animation.
    // That preference can be disabled for unrelated Windows chrome.
    true
}

pub(crate) const TOAST_HOLD: Duration = Duration::from_secs(4);
pub(crate) const TOAST_FADE: Duration = Duration::from_millis(120);

#[derive(Default)]
pub(crate) struct ToastClock {
    pub(crate) deadline: Option<Instant>,
    paused: Option<Duration>,
}

impl ToastClock {
    pub fn start(&mut self, now: Instant) {
        *self = Self {
            deadline: Some(now + TOAST_HOLD),
            paused: None,
        };
    }

    pub fn set_hovered(&mut self, hovered: bool, now: Instant) {
        if hovered && let Some(deadline) = self.deadline.filter(|deadline| *deadline > now) {
            self.paused = Some(deadline.duration_since(now));
            self.deadline = None;
        } else if !hovered && let Some(remaining) = self.paused.take() {
            self.deadline = Some(now + remaining);
        }
    }

    pub fn alpha(&self, now: Instant, motion_enabled: bool) -> f32 {
        if self.paused.is_some() {
            return 1.0;
        }
        let Some(deadline) = self.deadline else {
            return 0.0;
        };
        if now < deadline {
            return 1.0;
        }
        if !motion_enabled {
            return 0.0;
        }
        (1.0 - now.duration_since(deadline).as_secs_f32() / TOAST_FADE.as_secs_f32()).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_mark_blue_tracks_the_rendered_peak_even_at_constant_load() {
        let s = velt_core::SystemSummary {
            total_cpu_percent: 90.,
            memory_used_bytes: 10,
            memory_total_bytes: 16,
            ..Default::default()
        };
        for interval in [500, 1000, 2000] {
            let start = Instant::now();
            let mut mark = PaperMark::default();
            let mut seen = [false; 4];
            for frame in 0..=7 * interval / 20 {
                let ms = frame * 20;
                let t = start + Duration::from_millis(ms);
                mark.tick(t);
                mark.update(Some((ms / interval, &s)), true, t);
                let tallest = mark.bars().map(|(h, _)| h).fold(0., f32::max);
                let bluest = mark.bars().map(|(_, a)| a).fold(0., f32::max);
                for (i, (height, tint)) in mark.bars().enumerate() {
                    if tint == bluest {
                        assert!(tallest - height < 0.001, "wrong peak at {ms}ms");
                        seen[i] |= tint > 0.9 && height > 0.85;
                    }
                }
            }
            assert_eq!(seen, [true; 4], "sample interval {interval}");
            mark.tick(start + Duration::from_secs(20));
            assert!(!mark.pending());
        }
    }

    #[test]
    fn paper_mark_tracks_real_channels_retargets_and_parks() {
        let mut s = velt_core::SystemSummary {
            total_cpu_percent: 60.,
            memory_used_bytes: 4,
            memory_total_bytes: 8,
            gpu_name: "GPU".into(),
            gpu_utilization_percent: 15.,
            disk_throughput_available: true,
            disk_total_bytes_per_sec: 15 * 1048576,
            ..Default::default()
        };
        let mut m = PaperMark::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        m.update(Some((0, &s)), true, start);
        assert!(m.pending());
        assert!(m.tick(at(200)));
        assert!((0.34..1.).contains(&m.current[0]));
        assert!(m.tick(at(400)));
        assert_eq!(m.bars().position(|(_, a)| a == 1.), Some(0));
        assert!(m.pending());
        assert!(m.tick(at(900)));
        assert!(!m.pending());
        assert_eq!(PaperMark::levels(&s), [1., 0.6, 0.4, 0.6]);
        s.disk_total_bytes_per_sec = 240 * 1048576;
        m.update(Some((1000, &s)), true, at(1000));
        m.tick(at(1130));
        let mid = m.current;
        s.disk_throughput_available = false;
        s.gpu_utilization_percent = 90.;
        m.update(Some((1130, &s)), true, at(1130));
        assert_eq!(mid, m.current);
        m.tick(at(2030));
        assert_eq!(PaperMark::levels(&s)[3], 0.2);
        assert_eq!(m.bars().position(|(_, a)| a == 1.), Some(2));
        assert!(!m.tick(at(2130)));
        m.update(None, false, at(2130));
        assert!(!m.pending());
        assert_eq!(m.current, PaperMark::STILL);
    }

    #[test]
    fn app_motion_is_enabled_by_default_independent_of_windows_preference() {
        assert!(motion_enabled_by_default());
    }

    #[test]
    fn toast_holds_four_seconds_and_counts_only_unhovered_time() {
        let start = Instant::now();
        let mut clock = ToastClock::default();
        clock.start(start);
        assert_eq!(
            clock.alpha(start + TOAST_HOLD - Duration::from_millis(1), true),
            1.0
        );
        clock.set_hovered(true, start + Duration::from_secs(1));
        let leave = start + Duration::from_secs(8);
        assert_eq!(clock.alpha(leave, true), 1.0);
        assert!(clock.deadline.is_none());
        clock.set_hovered(false, leave);
        let deadline = leave + Duration::from_secs(3);
        assert_eq!(clock.deadline, Some(deadline));
        assert_eq!(clock.alpha(deadline, false), 0.0);
        assert!((clock.alpha(deadline + TOAST_FADE / 2, true) - 0.5).abs() < 0.01);
        assert_eq!(clock.alpha(deadline + TOAST_FADE, true), 0.0);
    }

    #[test]
    fn tween_uses_time_and_reverses_from_its_current_value() {
        let now = Instant::now();
        let ease = Ease::for_style(ThemeStyle::Neutral);
        let duration = Duration::from_millis(160);
        let mut tween = Tween::new(0.0, 1.0, now, duration, ease);
        assert_eq!(tween.value(now), 0.0);
        let reversal = now + Duration::from_millis(74);
        let current = tween.value(reversal);
        assert!((0.0..1.0).contains(&current));
        tween.retarget(0.0, reversal, duration, ease);
        assert_eq!(tween.value(reversal), current);
        assert!(tween.is_running(reversal));
        let late_frame = reversal + Duration::from_secs(2);
        assert_eq!(tween.value(late_frame), 0.0);
        assert!(!tween.is_running(late_frame));
        tween.retarget(1.0, late_frame, duration, ease);
        tween.finish();
        assert_eq!(tween.value(late_frame), 1.0);
        assert!(!tween.is_running(late_frame));
    }
}
