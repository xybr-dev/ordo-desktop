//! Whole-document validity of a Liturgy import.

use std::collections::BTreeSet;
use std::fmt;

use crate::identity::EntityId;

use super::{EntryLanguage, EntryRole, LiturgyDocument};

/// The part of a [`LiturgyDocument`] a problem is in. Positions are 0-based.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryPlace {
    /// The document itself.
    Document,
    /// What it says of its Celebration.
    Celebration,
    /// A reading.
    Reading(usize),
    /// A response.
    Response(usize),
}

/// A text of a [`LiturgyDocument`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiturgyField {
    Source,
    Title,
    Role,
    Language,
    Citation,
    Prompt,
    Text,
}

impl LiturgyField {
    /// The contract's name for it.
    fn member(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Title => "title",
            Self::Role => "role",
            Self::Language => "language",
            Self::Citation => "citation",
            Self::Prompt => "prompt",
            Self::Text => "text",
        }
    }
}

/// One reason a [`LiturgyDocument`] cannot be imported. Any problem excludes
/// the whole document (Decision 223).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LiturgyProblem {
    /// There is no reading.
    NoReading,
    /// A text that is present holds only white space.
    Blank {
        /// Where it is.
        place: EntryPlace,
        /// Which text.
        field: LiturgyField,
    },
    /// An entry has the identity of an earlier one.
    DuplicateId {
        /// The later entry.
        place: EntryPlace,
        /// The identity both have.
        id: EntityId,
    },
    /// A response follows a reading the document does not have.
    UnknownReading {
        /// The response's position.
        response: usize,
        /// The identity it names.
        id: EntityId,
    },
}

impl LiturgyProblem {
    /// The RFC 6901 JSON pointer of the offending value, in the file's shape.
    pub fn pointer(&self) -> String {
        let (place, member) = match self {
            Self::NoReading => (EntryPlace::Document, "readings"),
            Self::Blank { place, field } => (*place, field.member()),
            Self::DuplicateId { place, .. } => (*place, "id"),
            Self::UnknownReading { response, .. } => (EntryPlace::Response(*response), "follows"),
        };
        match place {
            EntryPlace::Document => format!("/{member}"),
            EntryPlace::Celebration => format!("/celebration/{member}"),
            EntryPlace::Reading(at) => format!("/readings/{at}/{member}"),
            EntryPlace::Response(at) => format!("/responses/{at}/{member}"),
        }
    }
}

impl fmt::Display for LiturgyProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoReading => f.write_str("the document has no reading"),
            Self::Blank { field, .. } => write!(f, "the {} is blank", field.member()),
            Self::DuplicateId { id, .. } => write!(f, "duplicate id {id}"),
            Self::UnknownReading { id, .. } => write!(f, "references unknown reading {id}"),
        }
    }
}

/// Every rule beyond the JSON shape; an empty result means the document is
/// valid. Problems are in document order.
pub fn validate_liturgy(document: &LiturgyDocument) -> Vec<LiturgyProblem> {
    let mut found = Problems::default();
    found.texts(
        EntryPlace::Document,
        [(LiturgyField::Source, document.source.as_deref())],
    );
    found.texts(
        EntryPlace::Celebration,
        [(
            LiturgyField::Title,
            Some(document.celebration.title.as_str()),
        )],
    );
    if document.readings.is_empty() {
        found.problems.push(LiturgyProblem::NoReading);
    }
    for (at, reading) in document.readings.iter().enumerate() {
        let place = EntryPlace::Reading(at);
        found.identity(place, reading.id);
        found.texts(
            place,
            [
                (LiturgyField::Role, unknown_role(&reading.role)),
                (LiturgyField::Language, unknown_language(&reading.language)),
                (LiturgyField::Citation, reading.citation.as_deref()),
                (LiturgyField::Title, reading.title.as_deref()),
                (LiturgyField::Text, Some(reading.text.for_operator())),
            ],
        );
    }
    for (at, response) in document.responses.iter().enumerate() {
        let place = EntryPlace::Response(at);
        found.identity(place, response.id);
        if let Some(id) = response.follows
            && document.followed_by(response).is_none()
        {
            let problem = LiturgyProblem::UnknownReading { response: at, id };
            found.problems.push(problem);
        }
        let prompt = response.prompt.as_ref();
        found.texts(
            place,
            [
                (LiturgyField::Role, unknown_role(&response.role)),
                (LiturgyField::Language, unknown_language(&response.language)),
                (LiturgyField::Prompt, prompt.map(|text| text.for_operator())),
                (LiturgyField::Text, Some(response.text.as_str())),
            ],
        );
    }
    found.problems
}

/// The problems found so far, and the identities already taken.
#[derive(Default)]
struct Problems {
    problems: Vec<LiturgyProblem>,
    ids: BTreeSet<EntityId>,
}

impl Problems {
    fn identity(&mut self, place: EntryPlace, id: EntityId) {
        if !self.ids.insert(id) {
            self.problems
                .push(LiturgyProblem::DuplicateId { place, id });
        }
    }

    fn texts<const N: usize>(
        &mut self,
        place: EntryPlace,
        texts: [(LiturgyField, Option<&str>); N],
    ) {
        for (field, text) in texts {
            if text.is_some_and(|text| text.trim().is_empty()) {
                self.problems.push(LiturgyProblem::Blank { place, field });
            }
        }
    }
}

fn unknown_role<T>(role: &EntryRole<T>) -> Option<&str> {
    match role {
        EntryRole::Known(_) => None,
        EntryRole::Other(written) => Some(written),
    }
}

fn unknown_language(language: &Option<EntryLanguage>) -> Option<&str> {
    match language {
        Some(EntryLanguage::NotUnderstood(written)) => Some(written),
        Some(EntryLanguage::Listed(_)) | None => None,
    }
}
