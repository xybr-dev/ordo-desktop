//! Writing Mass plans: create, save and restore.
//!
//! All SQL is a literal with parameters, run through the shared
//! fault-injecting `write` helper.

use std::collections::BTreeSet;

use domain::identity::{
    ArrangementId, CelebrationId, ChoirId, EntityId, HistorySessionId, ManagedAssetId, MassItemId,
    MassPlanId, RevisionId, ThemeId, Timestamp,
};
use domain::mass_planning::{
    Celebration, ChosenSong, ItemContent, LinkedEntry, LocalContent, MassPlan, MassPlanError,
    TitleAppearance,
};
use domain::song_library::ArchiveState;
use domain::themes::{Background, ordo_black};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};

use super::plan_read::{TABLE, load, plan_row, record, title_asset};
use super::rows::{self, Link};
use super::{
    MassPlanContent, MassPlanRecord, archive, celebrations, plan_content as content,
    plan_identities,
};
use crate::parish_store::write::{WriteSteps, insert_entity, timestamp_text, write};
use crate::reusable_content::entries::{EntryEdit, promote_entry};
use crate::reusable_content::links::EntryLink;
use crate::reusable_content::presentations::{Presentations, images_of};
use crate::reusable_content::responses::Responses;
use crate::worker::{Core, Sources};
use crate::{RecordKind, StorageError, map_error};

/// The records a plan's content names that must be stored.
#[derive(Default)]
struct Links {
    arrangements: BTreeSet<ArrangementId>,
    choirs: BTreeSet<ChoirId>,
    themes: BTreeSet<ThemeId>,
    /// The title Cue's picture.
    images: BTreeSet<ManagedAssetId>,
    /// The pictures the items' own content names.
    local_images: BTreeSet<ManagedAssetId>,
    entries: BTreeSet<EntryLink>,
    /// The entry revisions that bindings and copies name.
    pins: BTreeSet<(EntryLink, RevisionId)>,
    /// The Arrangement revisions that Song copies were made from.
    song_pins: BTreeSet<(ArrangementId, RevisionId)>,
}

impl Links {
    fn of(content: &MassPlanContent) -> Self {
        let mut links = Self::default();
        links.choirs.extend(content.details.choir);
        links.themes.extend(content.details.theme);
        match &content.title_cue.appearance {
            TitleAppearance::Theme(theme) => {
                links.themes.insert(*theme);
            }
            TitleAppearance::Background(Background::Image { asset, .. }) => {
                links.images.insert(*asset);
            }
            TitleAppearance::Inherit | TitleAppearance::Background(Background::Solid(_)) => {}
        }
        links.pins.extend(
            content
                .bindings
                .iter()
                .map(|(entry, revision)| (EntryLink::from(*entry), *revision)),
        );
        links.local_images = local_images(content);
        for section in content.sections.sections() {
            for item in section.items() {
                if let (Some(entry), Some(copy)) = (item.linked_entry(), item.local()) {
                    links.pins.insert((EntryLink::from(entry), copy.base));
                }
                links.themes.extend(item.theme());
                links
                    .entries
                    .extend(item.linked_entry().map(EntryLink::from));
                links.arrangements.extend(item.arrangement());
                if let ItemContent::Song(content) = item.content()
                    && let Some(ChosenSong::Library {
                        arrangement,
                        copy: Some(copy),
                    }) = &content.song
                {
                    links.song_pins.insert((*arrangement, copy.base));
                }
            }
        }
        links
    }
}

/// The pictures the items' own content names.
fn local_images(content: &MassPlanContent) -> BTreeSet<ManagedAssetId> {
    content
        .sections
        .sections()
        .iter()
        .flat_map(|section| section.items())
        .filter_map(|item| match item.content() {
            ItemContent::GeneralPresentation { source, .. } => source.content(),
            _ => None,
        })
        .flat_map(images_of)
        .collect()
}

/// A link that `previous` does not already hold needs its record stored. The
/// title Cue's picture always does, since the revision's row refers to it.
fn check_links(
    tx: &Transaction<'_>,
    content: &MassPlanContent,
    previous: Option<&MassPlanContent>,
) -> Result<(), StorageError> {
    let links = Links::of(content);
    let held = previous.map(Links::of).unwrap_or_default();
    let require = |sql, kind, id: EntityId| {
        if rows::exists(tx, sql, &id.to_string())? {
            Ok(())
        } else {
            Err(StorageError::MissingReference { kind, id })
        }
    };
    for id in links.arrangements.difference(&held.arrangements) {
        let sql = "SELECT 1 FROM arrangement WHERE id = ?1";
        require(sql, RecordKind::Arrangement, id.entity())?;
    }
    for id in links.choirs.difference(&held.choirs) {
        let sql = "SELECT 1 FROM choir WHERE id = ?1";
        require(sql, RecordKind::Choir, id.entity())?;
    }
    // Ordo Black is built in and never stored.
    let built_in = ordo_black().id();
    for id in links.themes.difference(&held.themes) {
        if *id != built_in {
            let sql = "SELECT 1 FROM theme WHERE id = ?1";
            require(sql, RecordKind::Theme, id.entity())?;
        }
    }
    for entry in links.entries.difference(&held.entries) {
        entry.require_stored(tx)?;
    }
    let local_images = links.local_images.difference(&held.local_images);
    for id in links.images.iter().chain(local_images) {
        let sql = "SELECT 1 FROM managed_asset WHERE id = ?1";
        require(sql, RecordKind::ManagedAsset, id.entity())?;
    }
    for (entry, revision) in links.pins.difference(&held.pins) {
        entry.require_revision(tx, *revision)?;
    }
    for (arrangement, revision) in links.song_pins.difference(&held.song_pins) {
        require_arrangement_revision(tx, *arrangement, *revision)?;
    }
    Ok(())
}

/// Refuses a base that is not a revision of the copied Arrangement.
fn require_arrangement_revision(
    tx: &Transaction<'_>,
    arrangement: ArrangementId,
    revision: RevisionId,
) -> Result<(), StorageError> {
    let sql = "SELECT 1 FROM edit_revision WHERE id = ?1 AND arrangement_id = ?2";
    let ids = params![revision.to_string(), arrangement.to_string()];
    let found = tx.query_row(sql, ids, |_| Ok(())).optional();
    found
        .map_err(map_error)?
        .ok_or(StorageError::MissingReference {
            kind: RecordKind::Revision,
            id: revision.entity(),
        })
}

/// Checks `content` by the plan's own rules.
fn build(
    id: MassPlanId,
    revision: RevisionId,
    celebration: &Celebration,
    content: MassPlanContent,
) -> Result<MassPlan, StorageError> {
    let active = ArchiveState::Active;
    content::checked(id, revision, celebration, content, active)
        .map_err(StorageError::MassPlanRefused)
}

/// Inserts one plan revision and the rows of the pictures its items name.
fn insert_revision(
    tx: &Transaction<'_>,
    ids: &mut Sources,
    steps: &mut WriteSteps,
    link: &Link,
    content: &MassPlanContent,
    at: Timestamp,
) -> Result<(), StorageError> {
    let text = content::encode(content).ok_or(StorageError::InvalidInput {
        field: "Mass plan",
        reason: "cannot be written",
    })?;
    let asset = title_asset(&content.title_cue);
    let revision = rows::insert(tx, ids, steps, &TABLE, link, &text, asset, at)?;
    for image in local_images(content) {
        // A picture that is already gone, which the current revision may
        // still name, has nothing left to keep.
        write(
            tx,
            steps,
            "INSERT INTO mass_plan_revision_image (revision_id, asset_id) \
             SELECT ?1, id FROM managed_asset WHERE id = ?2",
            params![revision.to_string(), image.to_string()],
        )?;
    }
    Ok(())
}

/// Inserts a plan of `celebration`, which is known and active, and its creation
/// revision.
pub(super) fn insert_plan(
    tx: &Transaction<'_>,
    ids: &mut Sources,
    steps: &mut WriteSteps,
    celebration: &Celebration,
    content: MassPlanContent,
    at: Timestamp,
) -> Result<MassPlanRecord, StorageError> {
    let created = timestamp_text(at)?;
    // Any identity will do: the rules checked do not read them.
    let any = EntityId::from_random_bytes([0; 16]);
    let built = build(
        MassPlanId::from_entity(any),
        RevisionId::from_entity(any),
        celebration,
        content,
    )?;
    let content = MassPlanContent::from(&built);
    let unclaimed = plan_identities::unclaimed(tx, None, &content)?;
    check_links(tx, &content, None)?;
    let id = insert_entity(ids, steps, RecordKind::MassPlan, |id, steps| {
        write(
            tx,
            steps,
            "INSERT INTO mass_plan (id, celebration_id, created_at) VALUES (?1, ?2, ?3)",
            params![id.to_string(), celebration.id().to_string(), created],
        )
    })?;
    let link = Link::creation(id);
    insert_revision(tx, ids, steps, &link, &content, at)?;
    let plan = MassPlanId::from_entity(id);
    plan_identities::claim(tx, steps, plan, &unclaimed)?;
    record(tx, plan)
}

/// New content for a plan over the revision it was based on.
pub(super) struct PlanEdit {
    pub(super) id: MassPlanId,
    pub(super) content: MassPlanContent,
    pub(super) session: HistorySessionId,
    pub(super) expected: RevisionId,
}

/// Saves one plan as an edit. Unchanged content writes nothing and gives the
/// plan at `expected`.
pub(super) fn save_over(
    tx: &Transaction<'_>,
    ids: &mut Sources,
    steps: &mut WriteSteps,
    edit: PlanEdit,
    at: Timestamp,
) -> Result<MassPlanRecord, StorageError> {
    let PlanEdit {
        id,
        content,
        session,
        expected,
    } = edit;
    let celebration = plan_row(tx, id)?.celebration;
    archive::require_active_plan(tx, id, celebration)?;
    rows::require_current(tx, &TABLE, id.entity(), expected)?;
    let current = record(tx, id)?;
    let celebration = celebrations::record(tx, celebration)?.celebration;
    let content = MassPlanContent::from(&build(id, expected, &celebration, content)?);
    let before = MassPlanContent::from(&current.plan);
    if before == content {
        return Ok(current);
    }
    let unclaimed = plan_identities::unclaimed(tx, Some(id), &content)?;
    check_links(tx, &content, Some(&before))?;
    let link = Link::edit(id.entity(), expected, session);
    insert_revision(tx, ids, steps, &link, &content, at)?;
    plan_identities::claim(tx, steps, id, &unclaimed)?;
    record(tx, id)
}

impl Core {
    pub(super) fn create_mass_plan(
        &mut self,
        celebration: CelebrationId,
        content: MassPlanContent,
    ) -> Result<MassPlanRecord, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let celebration = celebrations::require_known(&tx, celebration)?.celebration;
        archive::require_active_celebration(&tx, celebration.id())?;
        let stored = insert_plan(&tx, ids, &mut steps, &celebration, content, at)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    pub(super) fn save_mass_plan(
        &mut self,
        id: MassPlanId,
        content: MassPlanContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> Result<MassPlanRecord, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let edit = PlanEdit {
            id,
            content,
            session,
            expected,
        };
        let stored = save_over(&tx, ids, &mut steps, edit, at)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    /// Saves an earlier revision's content as a new revision over
    /// `expected`. The current content need not be readable.
    pub(super) fn restore_mass_plan_revision(
        &mut self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> Result<MassPlanRecord, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let (id, source) = load(&tx, revision)?;
        let celebration = plan_row(&tx, id)?.celebration;
        archive::require_active_plan(&tx, id, celebration)?;
        rows::require_current(&tx, &TABLE, id.entity(), expected)?;
        // A damaged current revision holds no link the new one may keep.
        let before = match load(&tx, expected) {
            Ok((_, current)) => {
                plan_identities::owned(&tx, id, &current.content)?.then_some(current.content)
            }
            Err(StorageError::RevisionIntegrity { .. }) => None,
            Err(error) => return Err(error),
        };
        let celebration = celebrations::record(&tx, celebration)?.celebration;
        let content = MassPlanContent::from(&build(id, expected, &celebration, source.content)?);
        let unclaimed = plan_identities::unclaimed(&tx, Some(id), &content)?;
        check_links(&tx, &content, before.as_ref())?;
        let link = Link::restoration(id.entity(), expected, revision);
        insert_revision(&tx, ids, &mut steps, &link, &content, at)?;
        plan_identities::claim(&tx, &mut steps, id, &unclaimed)?;
        let stored = record(&tx, id)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }

    /// Writes `reviewed` to the item's entry and moves the plan to it, in one
    /// transaction over both current revisions.
    #[allow(clippy::too_many_arguments)] // Both records' bases.
    pub(super) fn promote_mass_plan_item(
        &mut self,
        id: MassPlanId,
        item: MassItemId,
        reviewed: LocalContent,
        session: HistorySessionId,
        expected: RevisionId,
        expected_entry: RevisionId,
    ) -> Result<MassPlanRecord, StorageError> {
        let at = self.timestamp();
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let celebration = plan_row(&tx, id)?.celebration;
        archive::require_active_plan(&tx, id, celebration)?;
        rows::require_current(&tx, &TABLE, id.entity(), expected)?;
        let current = record(&tx, id)?.plan;
        let found = current
            .sections()
            .item(item)
            .ok_or(StorageError::MassPlanRefused(MassPlanError::UnknownItem(
                item,
            )))?;
        let refused = StorageError::MassPlanRefused;
        let entry = found
            .linked_entry()
            .ok_or_else(|| refused(MassPlanError::NoLibraryEntry(item)))?;
        if found.local().is_none() {
            return Err(refused(MassPlanError::NotChanged(item)));
        }
        let saved = match (entry, reviewed.clone()) {
            (LinkedEntry::Response(entry), LocalContent::Response(content)) => {
                let edit = EntryEdit {
                    id: entry,
                    session,
                    expected: expected_entry,
                    content,
                };
                promote_entry::<Responses>(&tx, ids, &mut steps, edit, at)?
            }
            (LinkedEntry::Presentation(entry), LocalContent::Presentation(content)) => {
                let edit = EntryEdit {
                    id: entry,
                    session,
                    expected: expected_entry,
                    content,
                };
                promote_entry::<Presentations>(&tx, ids, &mut steps, edit, at)?
            }
            _ => return Err(refused(MassPlanError::ContentNotAllowed(item))),
        };
        let before = MassPlanContent::from(&current);
        let celebration = celebrations::record(&tx, celebration)?.celebration;
        let mut plans = content::library(
            id,
            expected,
            &celebration,
            before.clone(),
            ArchiveState::Active,
        )
        .map_err(refused)?;
        // Any other identity will do: storage gives the revision its own.
        let any = RevisionId::from_entity(EntityId::from_random_bytes([0; 16]));
        plans
            .promote(id, any, item, reviewed, saved)
            .map_err(refused)?;
        let content = MassPlanContent::from(plans.plan(id).map_err(refused)?);
        if content != before {
            check_links(&tx, &content, Some(&before))?;
            let link = Link::edit(id.entity(), expected, session);
            insert_revision(&tx, ids, &mut steps, &link, &content, at)?;
        }
        let stored = record(&tx, id)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }
}
