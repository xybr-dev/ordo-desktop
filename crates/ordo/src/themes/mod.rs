//! The parish default Theme as the running app sees it.
//!
//! The Songs workspace composes, measures and draws slides with it. The
//! Presenter and the congregation output do not: they stay on Ordo Black
//! until a snapshot carries its own Theme.

pub(crate) mod editor;
pub(crate) mod history;
pub mod library;
pub(crate) mod runtime;
#[cfg(test)]
pub(crate) mod tests;

pub use runtime::{ParishTheme, compose, follow, install, parish_theme, refresh};
