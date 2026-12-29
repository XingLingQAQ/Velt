//! Disclosure state for the Users page, shared by its two list renderers.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::motion::{Ease, Tween};
use crate::{UserFlatEntry, UserSessionRow};

const FADE: Duration = Duration::from_millis(100);
const OPEN: Duration = Duration::from_millis(220);
const CLOSE: Duration = Duration::from_millis(120);

#[derive(Clone, Copy)]
struct Disclosure {
    height: Tween,
    opacity: Tween,
    open: bool,
}

impl Disclosure {
    fn change(previous: Option<Self>, open: bool, now: Instant, ease: Ease) -> Self {
        let old = if open { 0.0 } else { 1.0 };
        let height = previous.map_or(old, |motion| motion.height.value(now));
        let opacity = previous.map_or(old, |motion| motion.opacity.value(now));
        let end = f32::from(open);
        // Fade the outgoing contents first; the following rows then close the gap.
        let delay = if !open && opacity > 0.0 {
            FADE
        } else {
            Duration::ZERO
        };
        Self {
            height: Tween::new(
                height,
                end,
                now + delay,
                if open { OPEN } else { CLOSE },
                ease,
            ),
            opacity: Tween::new(opacity, end, now, FADE, ease),
            open,
        }
    }

    fn running(self, now: Instant) -> bool {
        self.height.is_running(now) || self.opacity.is_running(now)
    }
}

#[derive(Default)]
pub(crate) struct UserTreeMotion {
    sessions: HashMap<u32, Disclosure>,
    groups: HashMap<u32, HashMap<Arc<str>, Disclosure>>,
    frame: Option<Instant>,
}

impl UserTreeMotion {
    pub fn is_active(&self) -> bool {
        !self.sessions.is_empty() || !self.groups.is_empty()
    }

    pub fn shows_session_children(&self, id: u32) -> bool {
        self.sessions.contains_key(&id)
    }

    pub fn shows_group_children(&self, id: u32, key: &str) -> bool {
        self.groups
            .get(&id)
            .is_some_and(|groups| groups.contains_key(key))
    }

    pub fn change_session(&mut self, id: u32, open: bool, now: Instant, ease: Ease) {
        self.frame = Some(now);
        let motion = Disclosure::change(self.sessions.get(&id).copied(), open, now, ease);
        self.sessions.insert(id, motion);
    }

    pub fn change_group(&mut self, id: u32, key: Arc<str>, open: bool, now: Instant, ease: Ease) {
        self.frame = Some(now);
        let groups = self.groups.entry(id).or_default();
        let motion = Disclosure::change(groups.get(&key).copied(), open, now, ease);
        groups.insert(key, motion);
    }

    /// Returns whether closed descendants must be removed from the cached tree.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.frame = Some(now);
        let mut removed = false;
        let mut keep = |motion: &Disclosure| {
            let running = motion.running(now);
            removed |= !running && !motion.open;
            running
        };
        self.sessions.retain(|_, motion| keep(motion));
        self.groups.retain(|_, groups| {
            groups.retain(|_, motion| keep(motion));
            !groups.is_empty()
        });
        removed
    }

    pub fn retain_logins(&mut self, keep: impl Fn(u32) -> bool) {
        self.sessions.retain(|id, _| keep(*id));
        self.groups.retain(|id, _| keep(*id));
    }

    pub fn session(&self, id: u32, open: bool) -> Branch {
        self.sample(self.sessions.get(&id), open)
    }

    pub fn group(&self, id: u32, key: &str, open: bool) -> Branch {
        let motion = self.groups.get(&id).and_then(|groups| groups.get(key));
        self.sample(motion, open)
    }

    fn sample(&self, motion: Option<&Disclosure>, open: bool) -> Branch {
        if let (Some(motion), Some(now)) = (motion, self.frame) {
            Branch {
                fraction: motion.height.value(now),
                opacity: motion.opacity.value(now),
                // Don't allow a click on a moving or disappearing child row.
                interactive: open && !motion.running(now),
            }
        } else if open {
            Branch::OPEN
        } else {
            Branch {
                fraction: 0.0,
                opacity: 0.0,
                interactive: false,
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Branch {
    pub fraction: f32,
    pub opacity: f32,
    pub interactive: bool,
}

impl Branch {
    pub const OPEN: Self = Self {
        fraction: 1.0,
        opacity: 1.0,
        interactive: true,
    };

    pub fn nested(self, inner: Self) -> Self {
        Self {
            fraction: self.fraction * inner.fraction,
            opacity: self.opacity * inner.opacity,
            interactive: self.interactive && inner.interactive,
        }
    }
}

/// Position and visible interval of a row in scroll-content coordinates. Text
/// and icons keep their normal height while the branch reveals them.
#[derive(Clone, Copy)]
pub(crate) struct RowGeometry {
    pub top: f32,
    pub visible_top: f32,
    pub visible_bottom: f32,
    pub branch: Branch,
    pub chevron: f32,
    /// Only on session headers: end of the card and optional footer start.
    pub bottom: f32,
    pub footer: Option<f32>,
}

impl RowGeometry {
    fn at(top: f32, height: f32) -> Self {
        Self {
            top,
            visible_top: top,
            visible_bottom: top + height,
            branch: Branch::OPEN,
            chevron: 0.0,
            bottom: top + height,
            footer: None,
        }
    }

    fn reveal(&mut self, branch: Branch, start: f32, bottom: f32) {
        let lift = (1.0 - branch.fraction) * 6.0;
        self.top -= lift;
        self.visible_top = (self.visible_top - lift).max(start);
        self.visible_bottom = (self.visible_bottom - lift).min(bottom);
        self.branch = self.branch.nested(branch);
    }

    pub fn is_visible(self, top: f32, bottom: f32) -> bool {
        self.visible_bottom.min(bottom) > self.visible_top.max(top) && self.branch.opacity > 0.0
    }
}

pub(crate) struct TreeDimensions {
    pub session: f32,
    pub process: f32,
    pub footer: f32,
    pub gap: f32,
}

pub(crate) fn layout_rows(
    geometry: &mut Vec<RowGeometry>,
    rows: &[UserFlatEntry],
    users: &[UserSessionRow],
    motion: &UserTreeMotion,
    own_session: Option<u32>,
    dimensions: TreeDimensions,
) -> f32 {
    let TreeDimensions {
        session: session_h,
        process: row_h,
        footer: footer_h,
        gap: card_gap,
    } = dimensions;
    geometry.clear();
    let mut y = 0.0;
    let mut i = 0;
    while let Some(UserFlatEntry::Session { idx, expanded }) = rows.get(i) {
        let id = users[*idx].session_id;
        let session = motion.session(id, *expanded);
        let mut header = RowGeometry::at(y, session_h);
        header.chevron = session.fraction;
        let session_index = i;
        geometry.push(header);
        y += session_h;
        let children_top = y;
        i += 1;
        while let Some(entry) = rows.get(i) {
            match entry {
                UserFlatEntry::Session { .. } => break,
                UserFlatEntry::Process { .. } => {
                    geometry.push(RowGeometry::at(y, row_h));
                    y += row_h;
                    i += 1;
                }
                UserFlatEntry::ProcessGroup {
                    group_key,
                    expanded,
                    ..
                } => {
                    let group = motion.group(id, group_key, *expanded);
                    let mut header = RowGeometry::at(y, row_h);
                    header.chevron = group.fraction;
                    geometry.push(header);
                    y += row_h;
                    i += 1;
                    let start = i;
                    while matches!(
                        rows.get(i),
                        Some(UserFlatEntry::Process { in_group: true, .. })
                    ) {
                        i += 1;
                    }
                    let end = y + (i - start) as f32 * row_h * group.fraction;
                    for j in start..i {
                        let mut child = RowGeometry::at(y + (j - start) as f32 * row_h, row_h);
                        child.reveal(group, y, end);
                        geometry.push(child);
                    }
                    y = end;
                }
            }
        }
        let children_end = children_top + (y - children_top) * session.fraction;
        for child in &mut geometry[session_index + 1..i] {
            child.reveal(session, children_top, children_end);
        }
        let footer = if footer_h > 0.0 && Some(id) != own_session && session.fraction > 0.0 {
            Some(children_end)
        } else {
            None
        };
        y = children_end + footer.map_or(0.0, |_| footer_h * session.fraction);
        geometry[session_index].bottom = y;
        geometry[session_index].footer = footer;
        y += card_gap;
    }
    debug_assert_eq!(geometry.len(), rows.len());
    y
}
