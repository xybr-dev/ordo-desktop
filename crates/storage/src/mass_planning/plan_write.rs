//! Writing Mass plans: create, save and restore.
//!
//! All SQL is a literal with parameters, run through the shared
//! fault-injecting `write` helper.

use std::collections::BTreeSet;

use domain::identity::{
    ArrangementId, CelebrationId, ChoirId, EntityId, HistorySessionId, ManagedAssetId, MassPlanId,
    RevisionId, ThemeId,
};
use domain::mass_planning::{
    Celebration, Filling, MassPlan, MassPlanError, TemplateItemKind, TitleAppearance,
};
use domain::themes::{Background, ordo_black};
use rusqlite::{Transaction, TransactionBehavior, params};

use super::plan_read::{TABLE, load, plan_row, record, title_asset};
use super::rows::{self, Link};
use super::{MassPlanContent, MassPlanRecord, celebrations, plan_content as content};
use crate::parish_store::write::{WriteSteps, insert_entity, timestamp_text, write};
use crate::worker::Core;
use crate::{RecordKind, StorageError, identities, map_error};

/// The records a plan's content names that must be stored.
#[derive(Default)]
struct Links {
    arrangements: BTreeSet<ArrangementId>,
    choirs: BTreeSet<ChoirId>,
    themes: BTreeSet<ThemeId>,
    images: BTreeSet<ManagedAssetId>,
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
        for section in content.sections.sections() {
            for item in section.items() {
                links.themes.extend(item.theme());
                if let TemplateItemKind::Song { arrangement } = item.item().kind() {
                    links.arrangements.insert(*arrangement);
                }
                if let Some(Filling::Arrangement(arrangement)) = item.filling() {
                    links.arrangements.insert(*arrangement);
                }
            }
        }
        links
    }
}

/// A link that `previous` does not already hold needs its record stored. A
/// picture always does, since the revision's row refers to it.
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
    for id in &links.images {
        let sql = "SELECT 1 FROM managed_asset WHERE id = ?1";
        require(sql, RecordKind::ManagedAsset, id.entity())?;
    }
    Ok(())
}

/// Checks `content` by the plan's own rules.
fn build(
    id: MassPlanId,
    revision: RevisionId,
    celebration: &Celebration,
    content: MassPlanContent,
) -> Result<MassPlan, StorageError> {
    content::checked(id, revision, celebration, content).map_err(StorageError::MassPlanRefused)
}

/// Checks what `content` names and uses against the rest of the store.
/// `own` is `None` for a new plan.
fn check_store(
    tx: &Transaction<'_>,
    own: Option<MassPlanId>,
    content: &MassPlanContent,
    previous: Option<&MassPlanContent>,
) -> Result<(), StorageError> {
    let sql = "SELECT content FROM mass_plan_revision WHERE plan_id IS NOT ?1";
    let own = own.map(|id| id.to_string());
    let held = previous.map(|previous| &previous.sections);
    if let Some(error) = identities::taken(tx, sql, own.as_deref(), &content.sections, held)? {
        return Err(StorageError::MassPlanRefused(MassPlanError::Section(error)));
    }
    check_links(tx, content, previous)
}

fn text_of(content: &MassPlanContent) -> Result<String, StorageError> {
    content::encode(content).ok_or(StorageError::InvalidInput {
        field: "Mass plan",
        reason: "cannot be written",
    })
}

impl Core {
    pub(super) fn create_mass_plan(
        &mut self,
        celebration: CelebrationId,
        content: MassPlanContent,
    ) -> Result<MassPlanRecord, StorageError> {
        let at = self.timestamp();
        let created = timestamp_text(at)?;
        let (conn, ids, fault) = self.write_parts()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_error)?;
        let mut steps = WriteSteps::new(fault);
        let celebration = celebrations::require_known(&tx, celebration)?.celebration;
        // Any identity will do: the rules checked do not read them.
        let any = EntityId::from_random_bytes([0; 16]);
        let built = build(
            MassPlanId::from_entity(any),
            RevisionId::from_entity(any),
            &celebration,
            content,
        )?;
        let content = MassPlanContent::from(&built);
        check_store(&tx, None, &content, None)?;
        let text = text_of(&content)?;
        let id = insert_entity(ids, &mut steps, RecordKind::MassPlan, |id, steps| {
            write(
                &tx,
                steps,
                "INSERT INTO mass_plan (id, celebration_id, created_at) VALUES (?1, ?2, ?3)",
                params![id.to_string(), celebration.id().to_string(), created],
            )
        })?;
        let asset = title_asset(&content.title_cue);
        let link = Link::creation(id);
        rows::insert(&tx, ids, &mut steps, &TABLE, &link, &text, asset, at)?;
        let stored = record(&tx, MassPlanId::from_entity(id))?;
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
        let celebration = plan_row(&tx, id)?.celebration;
        rows::require_current(&tx, &TABLE, id.entity(), expected)?;
        let current = record(&tx, id)?;
        let celebration = celebrations::record(&tx, celebration)?.celebration;
        let content = MassPlanContent::from(&build(id, expected, &celebration, content)?);
        let before = MassPlanContent::from(&current.plan);
        if before == content {
            return Ok(current);
        }
        check_store(&tx, Some(id), &content, Some(&before))?;
        let text = text_of(&content)?;
        let asset = title_asset(&content.title_cue);
        let link = Link::edit(id.entity(), expected, session);
        rows::insert(&tx, ids, &mut steps, &TABLE, &link, &text, asset, at)?;
        let stored = record(&tx, id)?;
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
        rows::require_current(&tx, &TABLE, id.entity(), expected)?;
        let before = match load(&tx, expected) {
            Ok((_, current)) => Some(current.content),
            Err(StorageError::RevisionIntegrity { .. }) => None,
            Err(error) => return Err(error),
        };
        let celebration = celebrations::record(&tx, celebration)?.celebration;
        let content = MassPlanContent::from(&build(id, expected, &celebration, source.content)?);
        check_store(&tx, Some(id), &content, before.as_ref())?;
        let text = text_of(&content)?;
        let asset = title_asset(&content.title_cue);
        let link = Link::restoration(id.entity(), expected, revision);
        rows::insert(&tx, ids, &mut steps, &TABLE, &link, &text, asset, at)?;
        let stored = record(&tx, id)?;
        tx.commit().map_err(map_error)?;
        Ok(stored)
    }
}
