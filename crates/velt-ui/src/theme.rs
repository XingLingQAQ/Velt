//! Compatibility facade for the theme system. All definitions now live under
//! [`crate::themes`], split by theme directory.

pub use crate::themes::{
    AccentColor, MetricKind, Theme, ThemeBackdrop, ThemeId, ThemeMode, ThemeStyle, ThemeTokens,
};
