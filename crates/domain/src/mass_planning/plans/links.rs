//! How a plan uses Library entries: one bound revision per linked entry, and
//! changes made for one Mass.

use std::collections::BTreeMap;

use crate::identity::{GeneralPresentationId, MassItemId, MassPlanId, ResponseEntryId, RevisionId};
use crate::mass_planning::items::PlanItem;
use crate::mass_planning::plans::edit::update_item;
use crate::mass_planning::plans::error::MassPlanError;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::model::MassPlan;
use crate::mass_sections::MassSections;
use crate::reusable_content::{PresentationContent, ResponseContent, ReusableContentError};

/// A Library entry that a Mass item can link.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LinkedEntry {
    /// A response or prayer.
    Response(ResponseEntryId),
    /// A General Presentation.
    Presentation(GeneralPresentationId),
}

/// One revision for each of some entries, in entry order: a plan's bindings, or
/// the latest revisions the caller knows.
pub type EntryRevisions = BTreeMap<LinkedEntry, RevisionId>;

/// Content an item can hold for one Mass.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocalContent {
    /// Of a response or prayer item.
    Response(ResponseContent),
    /// Of a General Presentation item.
    Presentation(PresentationContent),
}

impl LocalContent {
    /// The content as its entry would keep it, or why no entry can hold it.
    pub(super) fn checked(self) -> Result<Self, ReusableContentError> {
        match self {
            Self::Response(content) => content.checked().map(Self::Response),
            Self::Presentation(content) => content.checked().map(Self::Presentation),
        }
    }
}

/// An item's own copy of its entry's content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalCopy {
    /// The entry revision it was made from.
    pub base: RevisionId,
    /// Valid under the entry's rules.
    pub content: LocalContent,
}

/// What the caller knows of an entry now.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntryFacts {
    /// Its current revision.
    pub latest: RevisionId,
    /// Whether it is archived.
    pub archived: bool,
}

/// How a linked item stands against its entry. None of this blocks a Mass.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LinkState {
    /// It has its own copy for this Mass.
    pub changed: bool,
    /// The entry has a revision other than the one the item uses, or than the
    /// one its copy was made from.
    pub moved_on: bool,
    /// The entry is archived.
    pub archived: bool,
}

/// The bindings `sections` need: each entry an item follows keeps the revision
/// in `held`, or else takes the one in `latest`.
pub(super) fn bind(
    held: &EntryRevisions,
    sections: &MassSections<PlanItem>,
    latest: &EntryRevisions,
) -> Result<EntryRevisions, MassPlanError> {
    let mut bound = EntryRevisions::new();
    for item in sections.sections().iter().flat_map(|s| s.items()) {
        if let Some(entry) = item.follows() {
            let revision = held
                .get(&entry)
                .or_else(|| latest.get(&entry))
                .ok_or_else(|| unknown(entry, item))?;
            bound.insert(entry, *revision);
        }
    }
    Ok(bound)
}

/// Refuses a followed entry without a binding, and a binding nothing follows.
pub(super) fn check_bindings(plan: &MassPlan) -> Result<(), MassPlanError> {
    let mut unused = plan.bindings.clone();
    for entry in plan.items().filter_map(PlanItem::follows) {
        if !plan.bindings.contains_key(&entry) {
            return Err(MassPlanError::MissingBinding(entry));
        }
        unused.remove(&entry);
    }
    match unused.into_keys().next() {
        Some(entry) => Err(MassPlanError::UnusedBinding(entry)),
        None => Ok(()),
    }
}

fn unknown(entry: LinkedEntry, item: &PlanItem) -> MassPlanError {
    MassPlanError::UnknownEntry {
        entry,
        item: item.title().for_operator().to_owned(),
    }
}

impl MassPlan {
    /// The revision each followed entry is shown at.
    pub fn bindings(&self) -> &EntryRevisions {
        &self.bindings
    }

    /// How a linked item stands, from what `facts` says of its entry now.
    pub fn link_state(
        &self,
        item: MassItemId,
        facts: impl FnOnce(LinkedEntry) -> Option<EntryFacts>,
    ) -> Result<LinkState, MassPlanError> {
        let item = self
            .sections
            .item(item)
            .ok_or(MassPlanError::UnknownItem(item))?;
        let entry = item
            .linked_entry()
            .ok_or(MassPlanError::NoLibraryEntry(item.id()))?;
        let facts = facts(entry).ok_or_else(|| unknown(entry, item))?;
        let copy = item.local();
        let used = match &copy {
            Some(copy) => copy.base,
            None => *self
                .bindings
                .get(&entry)
                .ok_or(MassPlanError::MissingBinding(entry))?,
        };
        Ok(LinkState {
            changed: copy.is_some(),
            moved_on: facts.latest != used,
            archived: facts.archived,
        })
    }
}

impl MassPlans {
    /// Moves one binding to the entry's newer revision `to`, for every item
    /// that follows it.
    pub fn update_link(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        entry: LinkedEntry,
        to: RevisionId,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            let bound = plan
                .bindings
                .get_mut(&entry)
                .ok_or(MassPlanError::NotBound(entry))?;
            if *bound == to {
                return Err(MassPlanError::LinkUpToDate(entry));
            }
            *bound = to;
            Ok(())
        })
    }

    /// Gives one item its own copy of the content it shows. `content` is that
    /// of revision `shown`, which the item's entry must be bound to.
    pub fn customize(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        shown: RevisionId,
        content: LocalContent,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            let (entry, copy) = linked_item(plan, item)?;
            if copy.is_some() {
                return Err(MassPlanError::ChangedForThisMass(item));
            }
            if plan.bindings.get(&entry) != Some(&shown) {
                return Err(MassPlanError::StaleContent(item));
            }
            let copy = LocalCopy {
                base: shown,
                content,
            };
            update_item(plan, item, |item| item.set_local(Some(copy)))?;
            plan.bindings = bind(&plan.bindings, &plan.sections, &EntryRevisions::new())?;
            Ok(())
        })
    }

    /// Replaces the content of a changed item. The entry is not touched.
    pub fn edit_local(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        content: LocalContent,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            let base = changed_item(plan, item)?.1.base;
            let copy = LocalCopy { base, content };
            update_item(plan, item, |item| item.set_local(Some(copy)))
        })
    }

    /// Drops an item's copy. It follows the plan's binding again, or binds the
    /// revision in `latest` when no other item follows its entry.
    pub fn return_to_library(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        latest: &EntryRevisions,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            changed_item(plan, item)?;
            update_item(plan, item, |item| item.set_local(None))?;
            plan.bindings = bind(&plan.bindings, &plan.sections, latest)?;
            Ok(())
        })
    }

    /// The plan's side of saving a changed item to its entry: `reviewed` was
    /// written as entry revision `saved`. The binding moves there, and the
    /// item follows it again only when its copy equals what was saved.
    pub fn promote(
        &mut self,
        id: MassPlanId,
        revision: RevisionId,
        item: MassItemId,
        reviewed: LocalContent,
        saved: RevisionId,
    ) -> Result<(), MassPlanError> {
        self.change(id, revision, |plan| {
            let (entry, copy) = changed_item(plan, item)?;
            if std::mem::discriminant(&reviewed) != std::mem::discriminant(&copy.content) {
                return Err(MassPlanError::ContentNotAllowed(item));
            }
            let reviewed = reviewed.checked().map_err(MassPlanError::Content)?;
            let kept = (copy.content != reviewed).then_some(LocalCopy {
                base: saved,
                content: copy.content,
            });
            update_item(plan, item, |item| item.set_local(kept))?;
            plan.bindings.insert(entry, saved);
            plan.bindings = bind(&plan.bindings, &plan.sections, &EntryRevisions::new())?;
            Ok(())
        })
    }
}

/// The entry an item links, and its copy if it has one.
fn linked_item(
    plan: &MassPlan,
    id: MassItemId,
) -> Result<(LinkedEntry, Option<LocalCopy>), MassPlanError> {
    let item = plan
        .sections
        .item(id)
        .ok_or(MassPlanError::UnknownItem(id))?;
    let entry = item
        .linked_entry()
        .ok_or(MassPlanError::NoLibraryEntry(id))?;
    Ok((entry, item.local()))
}

fn changed_item(
    plan: &MassPlan,
    id: MassItemId,
) -> Result<(LinkedEntry, LocalCopy), MassPlanError> {
    let (entry, copy) = linked_item(plan, id)?;
    Ok((entry, copy.ok_or(MassPlanError::NotChanged(id))?))
}
