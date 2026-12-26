//! Whole-document validity of a Liturgy import.

use std::collections::BTreeSet;
use std::fmt;

use crate::identity::EntityId;

use super::LiturgyDocument;

/// An entry of a [`LiturgyDocument`], by its 0-based position.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum EntryPlace {
    /// A reading.
    Reading(usize),
    /// A response.
    Response(usize),
}

/// One reason a [`LiturgyDocument`] cannot be imported. Any problem excludes
/// the whole document (Decision 223).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LiturgyProblem {
    /// There is no reading.
    NoReading,
    /// An entry has the identity of an earlier one.
    DuplicateId {
        /// The later entry.
        place: EntryPlace,
        /// The identity both have.
        id: EntityId,
    },
    /// A response follows something that is not a reading of the document.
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
        match self {
            Self::NoReading => "/readings".to_owned(),
            Self::DuplicateId { place, .. } => match place {
                EntryPlace::Reading(at) => format!("/readings/{at}/id"),
                EntryPlace::Response(at) => format!("/responses/{at}/id"),
            },
            Self::UnknownReading { response, .. } => format!("/responses/{response}/follows"),
        }
    }
}

impl fmt::Display for LiturgyProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoReading => f.write_str("the document has no reading"),
            Self::DuplicateId { id, .. } => write!(f, "duplicate id {id}"),
            Self::UnknownReading { id, .. } => write!(f, "references unknown reading {id}"),
        }
    }
}

/// Every rule between the parts of a document; an empty result means it is
/// valid. Problems are in document order.
pub fn validate_liturgy(document: &LiturgyDocument) -> Vec<LiturgyProblem> {
    let mut problems = Vec::new();
    let mut ids = BTreeSet::new();
    if document.readings.is_empty() {
        problems.push(LiturgyProblem::NoReading);
    }
    for (at, reading) in document.readings.iter().enumerate() {
        if !ids.insert(reading.id) {
            let place = EntryPlace::Reading(at);
            problems.push(LiturgyProblem::DuplicateId {
                place,
                id: reading.id,
            });
        }
    }
    for (at, response) in document.responses.iter().enumerate() {
        if !ids.insert(response.id) {
            let place = EntryPlace::Response(at);
            problems.push(LiturgyProblem::DuplicateId {
                place,
                id: response.id,
            });
        }
        if let Some(id) = response.follows
            && document.followed_by(response).is_none()
        {
            problems.push(LiturgyProblem::UnknownReading { response: at, id });
        }
    }
    problems
}
