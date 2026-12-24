//! The General Presentation kind.

use std::collections::BTreeSet;

use domain::identity::{EntityId, GeneralPresentationId, ManagedAssetId, RevisionId};
use domain::reusable_content::{
    GeneralPresentation, PresentationContent, ReusableContentError, SlideContent,
};
use domain::song_library::ArchiveState;
use rusqlite::{Transaction, params};

use super::entries::{Kind, Statements};
use super::links::EntryLink;
use super::{NamedContent, presentation_content};
use crate::mass_planning::rows::Table;
use crate::parish_store::write::{WriteSteps, write};
use crate::{RecordKind, StorageError};

const TABLE: Table = Table {
    head: "SELECT id FROM general_presentation_revision WHERE presentation_id = ?1 AND NOT EXISTS \
           (SELECT 1 FROM general_presentation_revision child \
           WHERE child.parent_id = general_presentation_revision.id) ORDER BY id LIMIT 2",
    chain: "SELECT id, parent_id, created_at FROM general_presentation_revision \
            WHERE presentation_id = ?1 ORDER BY id",
    load: "SELECT presentation_id, parent_id, kind, session_id, restored_from_id, content, \
           content_sha256, created_at, NULL FROM general_presentation_revision WHERE id = ?1",
    insert: "INSERT INTO general_presentation_revision (id, presentation_id, parent_id, kind, session_id, \
             restored_from_id, content, content_sha256, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    values: 9,
};

/// The images a presentation's Slides name.
pub(crate) fn images_of(content: &PresentationContent) -> BTreeSet<ManagedAssetId> {
    content
        .slides
        .iter()
        .filter_map(|slide| match slide.content {
            SlideContent::Image { image, .. } => image,
            SlideContent::Text { .. } => None,
        })
        .collect()
}

/// The General Presentation kind.
pub(crate) struct Presentations;

impl Kind for Presentations {
    type Id = GeneralPresentationId;
    type Content = PresentationContent;
    type Entry = GeneralPresentation;
    const RECORD: RecordKind = RecordKind::GeneralPresentation;
    const STATEMENTS: Statements = Statements {
        revisions: TABLE,
        list: "SELECT id, archived_at IS NOT NULL FROM general_presentation ORDER BY created_at, id",
        row: "SELECT created_at, archived_at FROM general_presentation WHERE id = ?1",
        is_archived: "SELECT archived_at IS NOT NULL FROM general_presentation WHERE id = ?1",
        insert: "INSERT INTO general_presentation (id, created_at) VALUES (?1, ?2)",
        set_archived: "UPDATE general_presentation SET archived_at = ?2 WHERE id = ?1",
        delete: &[
            "DELETE FROM general_presentation_revision_image WHERE revision_id IN \
             (SELECT id FROM general_presentation_revision WHERE presentation_id = ?1)",
            "DELETE FROM general_presentation_revision WHERE presentation_id = ?1",
            "DELETE FROM general_presentation WHERE id = ?1",
        ],
    };

    fn id(entity: EntityId) -> Self::Id {
        GeneralPresentationId::from_entity(entity)
    }

    fn entity(id: Self::Id) -> EntityId {
        id.entity()
    }

    fn link(id: Self::Id) -> EntryLink {
        EntryLink::Presentation(id)
    }

    fn build(
        id: Self::Id,
        state: NamedContent<Self::Content>,
        revision: RevisionId,
        archive: ArchiveState,
    ) -> Result<Self::Entry, ReusableContentError> {
        GeneralPresentation::hydrate(id, &state.name, state.content, revision, archive)
    }

    fn state(entry: &Self::Entry) -> NamedContent<Self::Content> {
        NamedContent {
            name: entry.name().to_owned(),
            content: entry.content().clone(),
        }
    }

    fn encode(state: &NamedContent<Self::Content>) -> Option<String> {
        presentation_content::encode(state)
    }

    fn decode(text: &str) -> Option<NamedContent<Self::Content>> {
        presentation_content::decode(text)
    }

    fn images(content: &Self::Content) -> BTreeSet<ManagedAssetId> {
        images_of(content)
    }

    fn keep_images(
        tx: &Transaction<'_>,
        steps: &mut WriteSteps,
        revision: RevisionId,
        content: &Self::Content,
    ) -> Result<(), StorageError> {
        for image in Self::images(content) {
            // An image that is already gone, which the current revision may
            // still name, has nothing left to keep.
            write(
                tx,
                steps,
                "INSERT INTO general_presentation_revision_image (revision_id, asset_id) \
                 SELECT ?1, id FROM managed_asset WHERE id = ?2",
                params![revision.to_string(), image.to_string()],
            )?;
        }
        Ok(())
    }
}
