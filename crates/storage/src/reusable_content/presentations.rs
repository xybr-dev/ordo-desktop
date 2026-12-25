//! The General Presentation kind.

use std::collections::BTreeSet;

use domain::identity::{
    EntityId, GeneralPresentationId, HistorySessionId, ManagedAssetId, PresentationSlideId,
    RevisionId,
};
use domain::reusable_content::{
    GeneralPresentation, PresentationContent, ReusableContentError, SlideContent,
};
use domain::song_library::ArchiveState;
use rusqlite::{Transaction, TransactionBehavior, params};

use super::entries::{Kind, Statements, record, require_editable, revise};
use super::links::EntryLink;
use super::{GeneralPresentationRecord, NamedContent, presentation_content};
use crate::assets::picture::{Picture, after_failed_commit, draw_asset_id};
use crate::assets::remove_files;
use crate::mass_planning::rows::Table;
use crate::parish_store::AssetUpload;
use crate::parish_store::write::{WriteSteps, timestamp_text, write};
use crate::worker::{AssetWriteParts, Core};
use crate::{RecordKind, StorageError, map_error};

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

/// The row of revision `?1` that names the image `?2`.
const IMAGE_OF_REVISION: &str = "SELECT 1 FROM general_presentation_revision_image \
                                 WHERE revision_id = ?1 AND asset_id = ?2";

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

/// Makes `picture` the image of the image Slide `slide`.
fn put_picture(
    content: &mut PresentationContent,
    slide: PresentationSlideId,
    picture: ManagedAssetId,
) -> Result<(), StorageError> {
    let refused = |reason| StorageError::InvalidInput {
        field: "slide",
        reason,
    };
    let found = content.slides.iter_mut().find(|found| found.id == slide);
    match found.map(|found| &mut found.content) {
        Some(SlideContent::Image { image, .. }) => {
            *image = Some(picture);
            Ok(())
        }
        Some(SlideContent::Text { .. }) => Err(refused("not an image Slide")),
        None => Err(refused("not in the content")),
    }
}

impl Core {
    /// Saves `content` over `expected` with `upload` stored as the image of
    /// `slide`, or writes nothing.
    pub(super) fn save_presentation_picture(
        &mut self,
        id: GeneralPresentationId,
        mut content: PresentationContent,
        slide: PresentationSlideId,
        upload: AssetUpload,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> Result<GeneralPresentationRecord, StorageError> {
        let picture = Picture::check(upload, "picture")?;
        let at = self.timestamp();
        let created = timestamp_text(at)?;
        let AssetWriteParts {
            conn,
            ids,
            fault,
            layout,
            asset_fault,
        } = self.asset_write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        require_editable::<Presentations>(&tx, id, expected)?;
        let asset = draw_asset_id(&tx, ids, layout)?;
        put_picture(&mut content, slide, asset)?;
        let outcome = (|| {
            picture.store(&tx, &mut steps, layout, asset_fault, asset, at, &created)?;
            let change = |state| NamedContent { content, ..state };
            let revision =
                revise::<Presentations>(&tx, ids, &mut steps, id, session, expected, change, at)?;
            Ok::<_, StorageError>((revision, record::<Presentations>(&tx, id)?))
        })();
        let (revision, stored) = match outcome {
            Ok(written) => written,
            Err(error) => {
                remove_files(layout, asset.entity());
                return Err(error);
            }
        };
        if let Err(error) = tx.commit() {
            let (asset, error) = (asset.entity(), map_error(error));
            after_failed_commit(conn, layout, asset, revision, IMAGE_OF_REVISION, error)?;
        }
        Ok(stored)
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::assets::AssetLayout;
    use crate::testing::TempDir;

    #[test]
    fn a_failed_picture_commit_succeeds_only_when_the_revision_names_the_picture() {
        let dir = TempDir::new("failed-picture-commit");
        let mut conn = Connection::open(dir.path().join("p.sqlite3")).expect("open");
        crate::migrations::open_and_migrate(&mut conn, &crate::migrations::bundled())
            .expect("migrate");
        let layout = AssetLayout::new(&dir.path().join("assets"));
        std::fs::create_dir_all(dir.path().join("assets")).expect("assets");
        let asset = EntityId::from_random_bytes([1; 16]);
        let revision = RevisionId::from_entity(EntityId::from_random_bytes([2; 16]));
        let presentation = EntityId::from_random_bytes([3; 16]);
        let failed = || StorageError::Sqlite("disk I/O error".to_owned());
        let settle = |conn: &Connection| {
            after_failed_commit(conn, &layout, asset, revision, IMAGE_OF_REVISION, failed())
        };
        std::fs::write(layout.path(asset), b"abc").expect("file");
        conn.execute(
            "INSERT INTO managed_asset (id, sha256, byte_len, media_type, created_at) \
             VALUES (?1, ?2, 3, 'image/png', '2023-11-14T22:13:20.000Z')",
            params![asset.to_string(), "a".repeat(64)],
        )
        .expect("asset row");
        conn.execute(
            "INSERT INTO general_presentation (id, created_at) \
             VALUES (?1, '2023-11-14T22:13:20.000Z')",
            params![presentation.to_string()],
        )
        .expect("presentation row");
        conn.execute(
            "INSERT INTO general_presentation_revision (id, presentation_id, kind, content, \
             content_sha256, created_at) \
             VALUES (?1, ?2, 'creation', '{}', ?3, '2023-11-14T22:13:20.000Z')",
            params![
                revision.to_string(),
                presentation.to_string(),
                "a".repeat(64)
            ],
        )
        .expect("revision row");

        // The revision does not name the picture yet: the error stands.
        assert_eq!(settle(&conn), Err(failed()));
        assert!(layout.path(asset).exists());

        conn.execute(
            "INSERT INTO general_presentation_revision_image (revision_id, asset_id) \
             VALUES (?1, ?2)",
            params![revision.to_string(), asset.to_string()],
        )
        .expect("image row");
        assert_eq!(settle(&conn), Ok(()));
        assert!(layout.path(asset).exists());
    }
}
