//! Reusable Library content beside Songs: Responses & Prayers and General
//! Presentations (Decision 257).
//!
//! The two kinds share no content record. Each entry is one saved state: an
//! identity, a name, valid content and its revision. The caller supplies every
//! identity, and an operation succeeds or changes nothing.

mod error;
mod general_presentation;
mod response;
mod response_entry;
mod saved;
mod slide;

pub use error::ReusableContentError;
pub use general_presentation::{GeneralPresentation, PresentationFinding};
pub(crate) use response::check_exchanges;
pub use response::{
    Exchange, LiturgicalRole, Prompt, PromptSpeaker, Response, ResponseContent, ResponseSpeaker,
};
pub use response_entry::{ResponseEntry, ResponseFinding};
pub use saved::ReferenceKind;
pub(crate) use saved::first_repeat;
pub(crate) use slide::unless_blank;
pub use slide::{DEFAULT_AUTO_PLAY_SECONDS, PresentationContent, PresentationSlide, SlideContent};

#[cfg(test)]
mod tests;
