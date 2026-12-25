//! Installation and Parish settings.
//!
//! A destination owns its own screens; `shell/` owns only the chrome that
//! hosts them. `MILESTONES.md` names this module's path, and the rest of the
//! Settings destination (displays) joins it here rather than growing the
//! shell.

pub mod installation;
pub mod pages;
pub mod parish;
