//! The Arrangement editor: its frame, task tabs and the Lyrics side.
//!
//! [`editor::ArrangementEditor`] owns one editor visit: the
//! [`crate::edit_session::EditSession`] (when the Arrangement is editable),
//! the Lyrics/Sequence task tabs and the three pane slots the shell lays out.
//! [`panes`] draws those slots; the sections pane, lyric editor and Inspector
//! bodies are replaced there without touching the frame.
//! [`port::LyricsPort`] lets the session commit through the one
//! [`crate::songs::LibraryStore`] queue, so the GPUI thread never waits on
//! storage.

pub mod add_section;
pub mod editor;
pub mod editor_pane;
pub mod fit;
pub mod navigator;
pub mod panes;
pub mod port;
pub mod review;
pub mod section_actions;
pub mod sections;
pub mod suggest;
#[cfg(test)]
pub(crate) mod tests;
mod view;

pub use editor::{ArrangementEditor, TaskTab};
