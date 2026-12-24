//! The Response and prayer kind.

use domain::identity::{EntityId, ResponseEntryId, RevisionId};
use domain::reusable_content::{ResponseContent, ResponseEntry, ReusableContentError};
use domain::song_library::ArchiveState;

use super::entries::{Kind, Statements};
use super::links::EntryLink;
use super::{NamedContent, response_content};
use crate::RecordKind;
use crate::mass_planning::rows::Table;

const TABLE: Table = Table {
    head: "SELECT id FROM response_entry_revision WHERE entry_id = ?1 AND NOT EXISTS \
           (SELECT 1 FROM response_entry_revision child \
           WHERE child.parent_id = response_entry_revision.id) ORDER BY id LIMIT 2",
    chain: "SELECT id, parent_id, created_at FROM response_entry_revision \
            WHERE entry_id = ?1 ORDER BY id",
    load: "SELECT entry_id, parent_id, kind, session_id, restored_from_id, content, \
           content_sha256, created_at, NULL FROM response_entry_revision WHERE id = ?1",
    insert: "INSERT INTO response_entry_revision (id, entry_id, parent_id, kind, session_id, \
             restored_from_id, content, content_sha256, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    values: 9,
};

/// The Response or prayer kind.
pub(crate) struct Responses;

impl Kind for Responses {
    type Id = ResponseEntryId;
    type Content = ResponseContent;
    type Entry = ResponseEntry;
    const RECORD: RecordKind = RecordKind::ResponseEntry;
    const STATEMENTS: Statements = Statements {
        revisions: TABLE,
        list: "SELECT id, archived_at IS NOT NULL FROM response_entry ORDER BY created_at, id",
        row: "SELECT created_at, archived_at FROM response_entry WHERE id = ?1",
        is_archived: "SELECT archived_at IS NOT NULL FROM response_entry WHERE id = ?1",
        insert: "INSERT INTO response_entry (id, created_at) VALUES (?1, ?2)",
        set_archived: "UPDATE response_entry SET archived_at = ?2 WHERE id = ?1",
        delete: &[
            "DELETE FROM response_entry_revision WHERE entry_id = ?1",
            "DELETE FROM response_entry WHERE id = ?1",
        ],
    };

    fn id(entity: EntityId) -> Self::Id {
        ResponseEntryId::from_entity(entity)
    }

    fn entity(id: Self::Id) -> EntityId {
        id.entity()
    }

    fn link(id: Self::Id) -> EntryLink {
        EntryLink::Response(id)
    }

    fn build(
        id: Self::Id,
        state: NamedContent<Self::Content>,
        revision: RevisionId,
        archive: ArchiveState,
    ) -> Result<Self::Entry, ReusableContentError> {
        ResponseEntry::hydrate(id, &state.name, state.content, revision, archive)
    }

    fn state(entry: &Self::Entry) -> NamedContent<Self::Content> {
        NamedContent {
            name: entry.name().to_owned(),
            content: entry.content().clone(),
        }
    }

    fn encode(state: &NamedContent<Self::Content>) -> Option<String> {
        response_content::encode(state)
    }

    fn decode(text: &str) -> Option<NamedContent<Self::Content>> {
        response_content::decode(text)
    }
}
