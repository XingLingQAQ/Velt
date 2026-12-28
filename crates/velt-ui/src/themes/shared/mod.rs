//! Shared primitives hosted by both the Fluent and Neutral themes.
//!
//! These modules depend only on `VeltUi`, `AppState`, the generic painter and
//! theme tokens; they must not import either concrete theme module. Fluent and
//! Neutral both compose them directly so a single-theme build stays warning-free.

pub(crate) mod graph;
pub(crate) mod kit;
pub(crate) mod pages;
pub(crate) mod toast;
pub(crate) mod tokens;
pub(crate) mod widgets;
