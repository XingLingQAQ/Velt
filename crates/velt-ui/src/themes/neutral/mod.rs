//! Neutral greyscale theme (prototype `src/neutral/`, shadcn/ui neutral palette).
//! Left navigation + bordered sheet, neutral Processes / Performance pages,
//! Fluent-hosted management pages restyled through neutral tokens, and a
//! skeleton-morph skin curtain.

pub(crate) mod frame;
pub(crate) mod pages;
pub(crate) mod performance;
pub(crate) mod processes;
pub(crate) mod settings;
pub mod state;
pub(crate) mod tokens;
pub(crate) mod widgets;

#[cfg(all(test, feature = "theme-switcher"))]
mod smoke_tests;
