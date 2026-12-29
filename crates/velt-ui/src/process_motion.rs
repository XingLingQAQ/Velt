//! Motion for visible process rows. No full-list clone, and rows that enter the
//! viewport after a reorder never animate in from an offscreen position.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use velt_state::ProcessListItem;

use crate::motion::{Ease, Tween};
use crate::painter::Rect;
use crate::theme::ThemeStyle;

const MOVE: Duration = Duration::from_millis(220);
#[cfg_attr(
    not(any(feature = "theme-fluent", feature = "theme-neutral")),
    allow(dead_code)
)]
const HEAT: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum RowKey {
    Category(velt_core::ProcessCategory),
    Process(u32, i64, bool),
}

impl RowKey {
    fn for_item(item: &ProcessListItem) -> Option<Self> {
        if let Some(h) = item.category_header {
            Some(Self::Category(h.category))
        } else {
            (item.row.create_time > 0).then_some(Self::Process(
                item.row.pid,
                item.row.create_time,
                item.is_group_child,
            ))
        }
    }
}

#[derive(Clone, Copy)]
struct Row {
    y: f32,
    offset: Option<Tween>,
    #[cfg_attr(
        not(any(feature = "theme-fluent", feature = "theme-neutral")),
        allow(dead_code)
    )]
    heat: [Option<Tween>; 5],
}

#[derive(Default)]
pub(crate) struct ProcessTableMotion {
    previous: HashMap<RowKey, Row>,
    current: HashMap<RowKey, Row>,
    frame: Option<Frame>,
    viewport: Rect,
    scroll: f32,
    changed_order: bool,
    moving: bool,
    heating: bool,
}

#[derive(Clone, Copy)]
struct Frame {
    now: Instant,
    ease: Ease,
    #[cfg_attr(
        not(any(feature = "theme-fluent", feature = "theme-neutral")),
        allow(dead_code)
    )]
    animate: bool,
    allow_reorder: bool,
    start_reorder: bool,
}

impl ProcessTableMotion {
    pub fn changed_order(&mut self, compatible: bool) {
        if compatible {
            self.changed_order = true;
        } else {
            self.clear();
        }
    }

    pub fn clear(&mut self) {
        self.previous.clear();
        self.current.clear();
        self.frame = None;
        self.changed_order = false;
        self.moving = false;
        self.heating = false;
    }

    pub fn is_active(&self) -> bool {
        self.moving || self.heating
    }

    pub fn is_reordering(&self) -> bool {
        self.moving
    }

    pub fn suppress_reorder(&mut self) {
        self.changed_order = false;
        // Keep the last painted frame guarded until the settled frame is drawn.
        for row in self.previous.values_mut() {
            row.offset = None;
        }
    }

    pub fn begin(
        &mut self,
        viewport: Rect,
        scroll: f32,
        style: ThemeStyle,
        now: Instant,
        animate: bool,
        stable_input: bool,
    ) {
        let old = self.viewport;
        let same_geometry = [
            old.x - viewport.x,
            old.y - viewport.y,
            old.w - viewport.w,
            old.h - viewport.h,
            scroll - self.scroll,
        ]
        .iter()
        .all(|d| d.abs() < 0.5);
        let allow_reorder = animate && stable_input && same_geometry;
        self.frame = Some(Frame {
            now,
            ease: Ease::for_style(style),
            animate,
            allow_reorder,
            start_reorder: self.changed_order && allow_reorder,
        });
        self.changed_order = false;
        self.viewport = viewport;
        self.scroll = scroll;
        self.current.clear();
        self.moving = false;
        self.heating = false;
    }

    pub fn row(&mut self, item: &ProcessListItem, y: f32, h: f32) -> f32 {
        if y + h <= self.viewport.y || y >= self.viewport.y + self.viewport.h {
            return y;
        }
        let Some(key) = RowKey::for_item(item) else {
            return y;
        };
        let frame = self.frame.expect("table motion frame");
        let before = self.previous.get(&key);
        let offset = before.and_then(|old| {
            if !frame.allow_reorder {
                return None;
            }
            if frame.start_reorder && (old.y - y).abs() > 0.5 {
                let existing = old.offset.map_or(0.0, |t| t.value(frame.now));
                Some(Tween::new(
                    old.y + existing - y,
                    0.0,
                    frame.now,
                    MOVE,
                    frame.ease,
                ))
            } else if (old.y - y).abs() < 0.5 {
                old.offset.filter(|t| t.is_running(frame.now))
            } else {
                None
            }
        });
        self.current.insert(
            key,
            Row {
                y,
                offset,
                heat: [None; 5],
            },
        );
        self.moving |= offset.is_some();
        y + offset.map_or(0.0, |t| t.value(frame.now))
    }

    #[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
    pub fn heat(&mut self, item: &ProcessListItem, metric: usize, target: f32) -> f32 {
        let Some(key) = RowKey::for_item(item) else {
            return target;
        };
        let Some(row) = self.current.get_mut(&key) else {
            return target;
        };
        let frame = self.frame.expect("table motion frame");
        let mut tween = self
            .previous
            .get(&key)
            .and_then(|old| old.heat[metric])
            .filter(|_| frame.animate)
            .unwrap_or_else(|| Tween::new(target, target, frame.now, HEAT, frame.ease));
        tween.retarget(target, frame.now, HEAT, frame.ease);
        self.heating |= tween.is_running(frame.now);
        row.heat[metric] = Some(tween);
        tween.value(frame.now)
    }

    pub fn end(&mut self) {
        std::mem::swap(&mut self.previous, &mut self.current);
        self.frame = None;
    }
}

#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
pub(crate) fn metric_index(col: velt_state::SortColumn) -> Option<usize> {
    use velt_state::SortColumn::*;
    match col {
        Cpu => Some(0),
        Memory => Some(1),
        Disk => Some(2),
        Net => Some(3),
        Gpu => Some(4),
        _ => None,
    }
}
