//! WinUI 3 / Fluent 2 theme (left navigation, Mica backdrop, 4/8px corners).
//!
//! Shared visuals live in `themes::shared`; this module keeps only the
//! Fluent-specific frame and transient state.

pub mod state;

#[cfg(any(feature = "theme-fluent", feature = "theme-neutral"))]
pub(crate) mod actions;
#[cfg(feature = "theme-fluent")]
pub(crate) mod frame;

#[cfg(all(test, feature = "theme-switcher"))]
mod smoke_tests;
