//! Disclosure geometry shared by the process and port lists. Exiting rows
//! stay paint-only; action regions always belong to the live projection.

use std::time::{Duration, Instant};

use velt_state::ProcessListItem;

use crate::motion::{Ease, Tween};
use crate::painter::{OpacityGuard, Rect};
use crate::{Painter, VeltUi};

const FADE: Duration = Duration::from_millis(100);
const OPEN: Duration = Duration::from_millis(220);
const CLOSE: Duration = Duration::from_millis(120);

#[derive(Clone, Copy)]
pub(crate) struct Disclosure {
    height: Tween,
    opacity: Tween,
}

#[derive(Clone, Copy)]
pub(crate) struct Reveal {
    pub fraction: f32,
    pub opacity: f32,
}

impl Disclosure {
    pub fn new(open: bool, previous: Option<Self>, now: Instant, ease: Ease) -> Self {
        let from = f32::from(!open);
        let to = f32::from(open);
        let current = previous.map_or(
            Reveal {
                fraction: from,
                opacity: from,
            },
            |d| d.sample(now),
        );
        let delay = if !open && current.opacity > 0.0 {
            FADE
        } else {
            Duration::ZERO
        };
        Self {
            height: Tween::new(
                current.fraction,
                to,
                now + delay,
                if open { OPEN } else { CLOSE },
                ease,
            ),
            // Opening uses a clip, not a per-row blend. Reversing after a fade
            // still picks up from the opacity that's currently on screen.
            opacity: Tween::new(
                if open && previous.is_none() {
                    1.0
                } else {
                    current.opacity
                },
                to,
                now,
                FADE,
                ease,
            ),
        }
    }

    pub fn sample(self, now: Instant) -> Reveal {
        Reveal {
            fraction: self.height.value(now),
            opacity: self.opacity.value(now),
        }
    }

    pub fn active(self, now: Instant) -> bool {
        self.height.is_running(now) || self.opacity.is_running(now)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BranchLayout {
    pub parent: usize,
    pub end: usize,
    pub child_h: f32,
    pub reveal: Reveal,
}

/// Per-row geometry for a list whose branch has a fixed child stride. The
/// rows keep their normal glyph sizes while crossing the reveal clip.
pub(crate) struct RowFrame {
    pub y: f32,
    pub crop: Option<Rect>,
    pub opacity: f32,
    pub suppress_hits: bool,
    pub chevron: Option<f32>,
}

impl RowFrame {
    pub fn opacity_layer(&self, painter: &Painter) -> Option<OpacityGuard> {
        self.crop
            .and_then(|r| painter.push_opacity(r, self.opacity))
    }

    pub fn checkpoint(&self, ui: &VeltUi) -> Option<(usize, usize, usize, usize)> {
        self.suppress_hits.then(|| ui.table_hit_checkpoint())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BranchFrame {
    layout: Option<BranchLayout>,
    parent_bottom: f32,
    viewport: Rect,
}

impl BranchFrame {
    pub fn new(layout: Option<BranchLayout>, viewport: Rect) -> Self {
        Self::with_parent_bottom(layout, viewport, 0.0)
    }

    pub fn with_parent_bottom(
        layout: Option<BranchLayout>,
        viewport: Rect,
        parent_bottom: f32,
    ) -> Self {
        Self {
            layout,
            parent_bottom,
            viewport,
        }
    }

    pub fn row(&mut self, index: usize, base_y: f32, h: f32) -> RowFrame {
        let mut frame = RowFrame {
            y: base_y,
            crop: None,
            opacity: 1.0,
            suppress_hits: false,
            chevron: None,
        };
        if let Some(layout) = self.layout {
            if index == layout.parent {
                self.parent_bottom = base_y + h;
                frame.chevron = Some(layout.reveal.fraction);
            }
            (frame.y, frame.crop) = layout.row(index, base_y, self.parent_bottom, self.viewport, h);
            if frame.crop.is_some() {
                frame.opacity = layout.reveal.opacity;
                frame.suppress_hits = true;
            }
        }
        frame
    }
}

impl BranchLayout {
    pub fn hiding_height(self) -> f32 {
        self.child_h * (1.0 - self.reveal.fraction)
    }

    pub fn child_range(self) -> std::ops::Range<usize> {
        self.parent + 1..self.end
    }

    pub fn row(
        self,
        index: usize,
        base_y: f32,
        parent_bottom: f32,
        rect: Rect,
        h: f32,
    ) -> (f32, Option<Rect>) {
        if index >= self.end {
            return (base_y - self.hiding_height(), None);
        }
        if !self.child_range().contains(&index) {
            return (base_y, None);
        }
        let lift = (1.0 - self.reveal.fraction) * 8.0;
        let bottom = parent_bottom + self.child_h * self.reveal.fraction;
        let y = base_y - lift;
        let top = parent_bottom.max(y).max(rect.y);
        let h = (bottom.min(y + h).min(rect.y + rect.h) - top).max(0.0);
        (y, Some(Rect::new(rect.x, top, rect.w, h)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProcessBranchKey {
    Process(u32, i64),
    Category(u8),
}

impl ProcessBranchKey {
    pub fn matches(self, item: &ProcessListItem) -> bool {
        match self {
            Self::Process(pid, ct) => {
                item.category_header.is_none()
                    && !item.is_group_child
                    && (item.row.pid, item.row.create_time) == (pid, ct)
            }
            Self::Category(id) => item.category_header.is_some_and(|h| h.category as u8 == id),
        }
    }

    pub fn open(self, item: &ProcessListItem) -> bool {
        item.category_header
            .map_or(item.is_expanded, |h| !h.collapsed)
    }

    pub fn children_end(self, items: &[ProcessListItem], parent: usize, tree: bool) -> usize {
        let depth = items[parent].row.depth;
        parent
            + 1
            + items[parent + 1..]
                .iter()
                .take_while(|item| {
                    item.category_header.is_none()
                        && match self {
                            Self::Category(_) => true,
                            Self::Process(..) => {
                                item.is_group_child || tree && item.row.depth > depth
                            }
                        }
                })
                .count()
    }
}

pub(crate) struct PortDisclosure {
    pub key: std::sync::Arc<str>,
    pub open: bool,
    pub motion: Disclosure,
}

impl PortDisclosure {
    #[cfg_attr(
        not(any(feature = "theme-fluent", feature = "theme-neutral")),
        allow(dead_code)
    )]
    pub fn matches(&self, key: &str, open: bool) -> bool {
        self.open == open && self.key.as_ref() == key
    }

    pub fn layout(&self, parent: usize, children: usize, row_h: f32, now: Instant) -> BranchLayout {
        BranchLayout {
            parent,
            end: parent + 1 + children,
            child_h: children as f32 * row_h,
            reveal: self.motion.sample(now),
        }
    }
}

pub(crate) struct ProcessDisclosure {
    pub key: ProcessBranchKey,
    pub open: bool,
    pub motion: Disclosure,
    pub ghosts: Vec<ProcessListItem>,
}

impl ProcessDisclosure {
    pub fn layout_extent(&self, layout: Option<BranchLayout>) -> f32 {
        layout.map_or(0.0, |b| {
            if self.open {
                -b.hiding_height()
            } else {
                b.child_h * b.reveal.fraction
            }
        })
    }

    pub fn layout(
        &self,
        live: &[ProcessListItem],
        row_h: f32,
        tree: bool,
        now: Instant,
    ) -> Option<BranchLayout> {
        let parent = live.iter().position(|item| self.key.matches(item))?;
        if self.open != self.key.open(&live[parent]) {
            return None;
        }
        let end = if self.open {
            self.key.children_end(live, parent, tree)
        } else {
            parent + 1 + self.ghosts.len()
        };
        (end > parent + 1).then_some(BranchLayout {
            parent,
            end,
            child_h: (end - parent - 1) as f32 * row_h,
            reveal: self.motion.sample(now),
        })
    }
}

pub(crate) fn process_paint_rows<'a>(
    items: &'a [ProcessListItem],
    disclosure: Option<&'a ProcessDisclosure>,
    layout: Option<BranchLayout>,
) -> impl Iterator<Item = &'a ProcessListItem> + 'a {
    let (before, after) = items.split_at(layout.map_or(items.len(), |b| b.parent + 1));
    let ghosts = disclosure
        .filter(|_| layout.is_some())
        .map_or(&[][..], |d| d.ghosts.as_slice());
    before.iter().chain(ghosts).chain(after)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeStyle;

    #[test]
    fn branch_reveals_full_height_rows_and_closes_after_the_fade() {
        let t = Instant::now();
        let ease = Ease::for_style(ThemeStyle::Paper);
        let open = Disclosure::new(true, None, t, ease);
        let make = |reveal| BranchLayout {
            parent: 1,
            end: 4,
            child_h: 80.0,
            reveal,
        };
        let viewport = Rect::new(0.0, 0.0, 120.0, 240.0);
        let rect = Rect::new(0.0, viewport.y, viewport.w, viewport.h);
        let branch = make(open.sample(t));
        assert_eq!(branch.row(2, 80.0, 80.0, rect, 30.0).1.unwrap().h, 0.0);
        assert_eq!(branch.row(4, 160.0, 80.0, rect, 30.0).0, 80.0);
        let middle = open.sample(t + Duration::from_millis(60));
        assert!(middle.fraction > 0.0 && middle.fraction < 1.0);
        let branch = make(middle);
        let (y, crop) = branch.row(2, 80.0, 80.0, rect, 30.0);
        assert!(y < 80.0 && crop.unwrap().h > 0.0);
        let t = t + OPEN;
        let close = Disclosure::new(false, None, t, ease);
        assert_eq!(close.sample(t + FADE).fraction, 1.0);
        assert_eq!(close.sample(t + FADE).opacity, 0.0);
        assert!(!close.active(t + FADE + CLOSE));
        let at = t + Duration::from_millis(40);
        let reverse = Disclosure::new(true, Some(close), at, ease);
        assert_eq!(reverse.sample(at).opacity, close.sample(at).opacity);
    }
}
