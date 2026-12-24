//! Parish Themes: their records, linear revision chains and the parish default
//! (Decisions 97, 98, 103 and 104).
//!
//! A Theme's current state is its revision without a child. Every write is one
//! immediate transaction, committed together with any new background picture.
//! Ordo Black is never stored: no default row means it is the default.

pub(crate) mod content;
mod read;
mod write;

use domain::identity::{RevisionId, ThemeId, Timestamp};
use domain::revisions::RevisionKind;
use domain::themes::{Theme, ThemeSettings};

use crate::StorageError;
use crate::parish_store::{AssetUpload, ManagedAssetRecord};

/// Description of the Theme to create. A copy of a Theme passes its source's
/// settings and no picture, so both share the one stored asset.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NewTheme {
    /// Stored trimmed; blank is refused.
    pub name: String,
    pub settings: ThemeSettings,
    /// A new picture, stored with the Theme. It replaces the asset of the
    /// image background in `settings`.
    pub background: Option<AssetUpload>,
}

/// One stored Theme in its current state.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeRecord {
    pub theme: Theme,
    /// The background image asset, if the settings use one.
    pub background: Option<ManagedAssetRecord>,
    pub created_at: Timestamp,
    /// When the Theme was archived, if it has been.
    pub archived_at: Option<Timestamp>,
    pub is_parish_default: bool,
}

/// A Theme whose current state cannot be read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DamagedTheme {
    pub id: ThemeId,
    pub error: StorageError,
    pub is_parish_default: bool,
    /// Whether it was archived, which its damaged content cannot say.
    pub archived: bool,
}

/// Every stored Theme, archived or not, ordered by creation time and identity.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeList {
    pub themes: Vec<ThemeRecord>,
    /// Themes left out of `themes` because they are damaged.
    pub damaged: Vec<DamagedTheme>,
}

/// One saved state in a Theme's history.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeRevision {
    /// The Theme as this revision saved it; its revision is this one.
    pub theme: Theme,
    /// The revision before it; `None` for the creation revision.
    pub parent: Option<RevisionId>,
    pub kind: RevisionKind,
    /// The revision a `Restoration` brought back.
    pub restored_from: Option<RevisionId>,
    pub created_at: Timestamp,
}

/// One place in a Theme's history, readable or damaged.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeHistoryEntry {
    pub id: RevisionId,
    /// `None` when the stored time cannot be read.
    pub created_at: Option<Timestamp>,
    /// The saved state, or why it cannot be read or restored.
    pub revision: Result<ThemeRevision, StorageError>,
}

#[cfg(test)]
mod tests {
    #[test]
    fn sql_is_never_built_from_strings() {
        let sources = [
            ("content.rs", include_str!("content.rs")),
            ("read.rs", include_str!("read.rs")),
            ("write.rs", include_str!("write.rs")),
        ];
        for (name, text) in sources {
            for needle in ["format!", "execute_batch", "concat!", "push_str"] {
                assert!(!text.contains(needle), "{name} contains {needle}");
            }
        }
    }
}
