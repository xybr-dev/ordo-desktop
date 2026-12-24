//! Why a reusable content operation is refused.

use std::fmt;

use crate::identity::{ExchangeId, PresentationSlideId};
use crate::reusable_content::saved::ReferenceKind;

/// Why an operation on a Response or General Presentation entry is refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReusableContentError {
    /// The name is empty once trimmed.
    BlankName,
    /// An edit or rename names the current revision.
    RevisionUnchanged,
    /// An archived entry is restored before it is edited or renamed.
    Archived,
    /// Archive names an archived entry.
    AlreadyArchived,
    /// Restore or permanent deletion names an active entry.
    NotArchived,
    /// The language is not in Ordo's list.
    UnlistedLanguage(String),
    /// The entry's own header text is blank.
    BlankHeader,
    /// An exchange has a prompt with blank text.
    BlankPrompt(ExchangeId),
    /// An exchange identity is used twice, or a copy takes one of its source's.
    DuplicateExchange(ExchangeId),
    /// A Slide identity is used twice, or a copy takes one of its source's.
    DuplicateSlide(PresentationSlideId),
    /// An auto-play time is under one second.
    ZeroAutoPlay,
    /// A duplicate names its source's entry identity.
    DuplicateIdentity,
    /// A duplicate names its source's revision.
    DuplicateRevision,
    /// A duplicate needs one new identity per exchange or Slide.
    IdentityCount { expected: usize, given: usize },
    /// Retained records of these kinds still refer to the entry.
    Referenced(Vec<ReferenceKind>),
}

impl fmt::Display for ReusableContentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlankName => f.write_str("the entry name is blank"),
            Self::RevisionUnchanged => f.write_str("the change needs a new revision"),
            Self::Archived => f.write_str("the entry is archived"),
            Self::AlreadyArchived => f.write_str("the entry is already archived"),
            Self::NotArchived => f.write_str("the entry is not archived"),
            Self::UnlistedLanguage(language) => {
                write!(f, "{language:?} is not in the language list")
            }
            Self::BlankHeader => f.write_str("the header text is blank"),
            Self::BlankPrompt(id) => {
                write!(f, "the prompt of exchange {} is blank", id.entity())
            }
            Self::DuplicateExchange(id) => {
                write!(f, "exchange identity {} is used twice", id.entity())
            }
            Self::DuplicateSlide(id) => {
                write!(f, "Slide identity {} is used twice", id.entity())
            }
            Self::ZeroAutoPlay => f.write_str("an auto-play time is under one second"),
            Self::DuplicateIdentity => f.write_str("the copy needs its own entry identity"),
            Self::DuplicateRevision => f.write_str("the copy needs its own revision"),
            Self::IdentityCount { expected, given } => {
                write!(f, "the copy needs {expected} new identities, not {given}")
            }
            Self::Referenced(kinds) => {
                let names: Vec<&str> = kinds.iter().map(|kind| kind.plural()).collect();
                write!(f, "the entry is still referred to by {}", names.join(", "))
            }
        }
    }
}

impl std::error::Error for ReusableContentError {}
