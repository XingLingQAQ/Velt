//! Page-level UI rendering modules split by tab.

mod history;
pub(crate) mod hunter;
pub(crate) mod memory_cleaner;
mod metrics;
pub(crate) mod performance;
pub(crate) mod processes;
mod services;
pub(crate) mod settings;
pub(crate) mod startup;
pub(crate) mod user_tree;
pub(crate) mod users;

/// Paper's shared content edge, in DIPs. The strip extends beyond this edge
/// by one cell padding, so readings line up with the headline.
fn paper_gutter(width: f32) -> f32 {
    if width < 760.0 { 16.0 } else { 32.0 }
}

/// Keep metric totals, sort captions and data aligned under column resizing.
pub(crate) fn metric_inset(width: f32) -> f32 {
    if width >= 94.0 { 12.0 } else { 5.0 }
}
