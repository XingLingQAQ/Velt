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

    fn sample(self, x: f32) -> f32 {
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
