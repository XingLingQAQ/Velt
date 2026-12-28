//! Shared table primitives (inline row actions).

use crate::painter::{FontStyle, Painter, Rect, TextAlign};
use crate::theme::Theme;
use crate::{HitRegion, UiAction};

/// Inline text action link rendered inside a table's trailing action column.
#[derive(Clone, Copy)]
pub(crate) struct InlineAction<'a> {
    pub label: &'a str,
    pub width: f32,
    pub danger: bool,
    pub enabled: bool,
}

/// Draws horizontally centered inline action links inside `[cell_x, cell_x + cell_w]`.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub(crate) fn draw_inline_actions(
    painter: &Painter,
    theme: &Theme,
    hit_regions: &mut Vec<HitRegion>,
    cell_x: f32,
    cell_w: f32,
    rr: Rect,
    gap: f32,
    actions: &[InlineAction<'_>],
    make_action: &mut dyn FnMut(usize) -> Option<UiAction>,
) {
    if actions.is_empty() {
        return;
    }
    let mut total_w = gap * (actions.len().saturating_sub(1)) as f32;
    for act in actions.iter() {
        total_w += act.width;
    }
    let mut x = (cell_x + (cell_w - total_w) * 0.5).round();
    for (i, act) in actions.iter().enumerate() {
        let ar = Rect::new(x, rr.y, act.width, rr.h);
        let color = if !act.enabled {
            &theme.text_3
        } else if act.danger {
            &theme.danger
        } else {
            &theme.text_2
        };
        painter.draw_text(act.label, ar, FontStyle::Small, TextAlign::Center, color);
        if act.enabled
            && let Some(ui_action) = make_action(i)
        {
            super::widgets::push_hit(hit_regions, ar, ui_action);
        }
        x += act.width + gap;
    }
}
