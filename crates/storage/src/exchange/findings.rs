//! The findings a read of an `.ordo` file reports.

use std::cmp::Ordering;

/// What kind of problem a [`Finding`] names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FindingCode {
    /// The archive or its manifest is malformed, unsafe, unlisted or tampered
    /// with (and anything else about the container itself).
    Container,
    /// The payload does not match the song-import contract.
    Schema,
    /// The payload names a contract version this build does not read.
    UnsupportedVersion,
    /// A Sequence entry names a section the Arrangement does not have.
    MissingReference,
    /// An Arrangement's recorded content hash differs from the recomputed one.
    HashMismatch,
    /// The container is a well-formed Ordo file of another kind.
    WrongKind,
    /// A song-import container lists assets, which it never carries.
    Assets,
    /// The file could not be read from disk.
    Unreadable,
}

/// One reason a file cannot be imported.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
    /// What kind of problem it is.
    pub code: FindingCode,
    /// An RFC 6901 JSON Pointer into the payload; empty for a container-level
    /// finding.
    pub pointer: String,
    /// The technical detail, for **View technical details**.
    pub message: String,
}

impl Finding {
    pub(crate) fn new(
        code: FindingCode,
        pointer: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            pointer: pointer.into(),
            message: message.into(),
        }
    }

    pub(crate) fn container(message: impl Into<String>) -> Self {
        Self::new(FindingCode::Container, "", message)
    }
}

/// Most findings one read lists. A reviewer acts on the first few; a broken
/// file of thousands of records must not build thousands of them.
const MAX_FINDINGS: usize = 200;

/// Adds `finding`, or once at the ceiling a note that there are more.
pub(super) fn report(findings: &mut Vec<Finding>, finding: Finding) {
    match findings.len().cmp(&MAX_FINDINGS) {
        Ordering::Less => findings.push(finding),
        Ordering::Equal => findings.push(Finding::new(
            findings
                .last()
                .map_or(FindingCode::Container, |last| last.code),
            "",
            format!("More problems were found; only the first {MAX_FINDINGS} are listed."),
        )),
        Ordering::Greater => {}
    }
}
