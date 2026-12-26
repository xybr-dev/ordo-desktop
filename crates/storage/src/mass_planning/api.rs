//! The Celebration and Mass plan operations of [`Storage`].

use std::future::Future;

use domain::identity::{
    CelebrationId, HistorySessionId, MassItemId, MassPlanId, MassTemplateId, RevisionId, ThemeId,
};
use domain::mass_planning::{CelebrationDetails, LocalContent, PlanRecord};

use super::{
    CelebrationList, CelebrationRecord, LiturgyCopy, LiturgyOrigin, MadeInStep, MassPlanContent,
    MassPlanHistoryEntry, MassPlanList, MassPlanRecord, MassPlanReuse, MassPlanningList,
    PlanningHistoryEntry, PlanningRemoval, ReuseInto, ReusedMassPlans,
};
use crate::worker::{self, Core};
use crate::{Storage, StorageError};

impl Storage {
    /// Every Celebration; a damaged one is listed apart and hides no other.
    pub fn celebrations(
        &self,
    ) -> impl Future<Output = Result<CelebrationList, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| core.celebrations())
    }

    /// One Celebration, or `NotFound`.
    pub fn celebration(
        &self,
        id: CelebrationId,
    ) -> impl Future<Output = Result<CelebrationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.celebration(id)
        })
    }

    /// Creates a Celebration with its creation revision.
    pub fn create_celebration(
        &self,
        details: CelebrationDetails,
    ) -> impl Future<Output = Result<CelebrationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.create_celebration(details)
        })
    }

    /// Saves new details over `expected_parent` as an edit of `session`,
    /// writing no plan. Unchanged details write no revision. A current revision
    /// that cannot be read may be written over, which repairs the record.
    pub fn save_celebration(
        &self,
        id: CelebrationId,
        details: CelebrationDetails,
        session: HistorySessionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<CelebrationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.save_celebration(id, details, session, expected_parent)
        })
    }

    /// A Celebration's revisions, oldest first. A damaged revision is listed
    /// with its error; a chain that is not one line fails the call.
    pub fn celebration_history(
        &self,
        id: CelebrationId,
    ) -> impl Future<Output = Result<Vec<PlanningHistoryEntry<CelebrationDetails>>, StorageError>> + use<>
    {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.celebration_history(id)
        })
    }

    /// Saves an earlier revision's details as a new `restoration` revision,
    /// under the same conflict rule as a save.
    pub fn restore_celebration_revision(
        &self,
        revision: RevisionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<CelebrationRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.restore_celebration_revision(revision, expected_parent)
        })
    }

    /// What [`Self::celebrations`] and [`Self::mass_plans`] return, from one
    /// transaction, so that neither list is newer than the other.
    pub fn mass_planning(
        &self,
    ) -> impl Future<Output = Result<MassPlanningList, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.mass_planning()
        })
    }

    /// Every Mass plan and the identities plans have used; a damaged one is
    /// listed apart and hides no other.
    pub fn mass_plans(&self) -> impl Future<Output = Result<MassPlanList, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| core.mass_plans())
    }

    /// One Mass plan, or `NotFound`.
    pub fn mass_plan(
        &self,
        id: MassPlanId,
    ) -> impl Future<Output = Result<MassPlanRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| core.mass_plan(id))
    }

    /// Creates a plan of `celebration` with its creation revision.
    ///
    /// The caller has already checked that the schedule fits the Celebration,
    /// as `MassPlans` does. Storage does not: it applies the rules of a stored
    /// plan, and a stored schedule may stop fitting when its Celebration moves.
    pub fn create_mass_plan(
        &self,
        celebration: CelebrationId,
        content: MassPlanContent,
    ) -> impl Future<Output = Result<MassPlanRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.create_mass_plan(celebration, content)
        })
    }

    /// [`Self::create_mass_plan`] for a step that offers Undo. The second value
    /// is what [`Self::undo_making_mass_plans`] takes.
    pub fn add_mass_plan(
        &self,
        celebration: CelebrationId,
        content: MassPlanContent,
    ) -> impl Future<Output = Result<(MassPlanRecord, MadeInStep), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            let plan = core.create_mass_plan(celebration, content)?;
            let made = MadeInStep::new(None, [&plan]);
            Ok((plan, made))
        })
    }

    /// Reuses plans for another Celebration by the rules of
    /// `MassPlans::reuse_together`, in one transaction. When one of them cannot
    /// be used, nothing is written.
    pub fn reuse_mass_plans(
        &self,
        into: ReuseInto,
        plans: Vec<MassPlanReuse>,
    ) -> impl Future<Output = Result<ReusedMassPlans, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.reuse_mass_plans(into, plans)
        })
    }

    /// Removes exactly what one step made: its plans, and its Celebration when
    /// the step made that too.
    ///
    /// Refused, removing nothing, when one of them has another revision, is
    /// archived or is gone, or when the Celebration has another plan.
    pub fn undo_making_mass_plans(
        &self,
        made: MadeInStep,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.undo_making_mass_plans(made)
        })
    }

    /// Saves new content over `expected_parent` as an edit of `session`.
    /// Unchanged content writes no revision.
    pub fn save_mass_plan(
        &self,
        id: MassPlanId,
        content: MassPlanContent,
        session: HistorySessionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<MassPlanRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.save_mass_plan(id, content, session, expected_parent)
        })
    }

    /// Saves a changed item's `reviewed` content to its Library entry and
    /// moves the plan there, in one transaction.
    ///
    /// A newer plan is `StaleRevision` and a newer entry is
    /// `StaleEntryRevision`; either writes nothing.
    pub fn promote_mass_plan_item(
        &self,
        id: MassPlanId,
        item: MassItemId,
        reviewed: LocalContent,
        session: HistorySessionId,
        expected_parent: RevisionId,
        expected_entry: RevisionId,
    ) -> impl Future<Output = Result<MassPlanRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.promote_mass_plan_item(
                id,
                item,
                reviewed,
                session,
                expected_parent,
                expected_entry,
            )
        })
    }

    /// Copies a reviewed liturgy file into plans in one transaction and gives
    /// them in the order asked. Each new revision keeps `origin`; unchanged
    /// content writes no revision. The copy is an edit session of its own.
    ///
    /// When a plan or the date of its Celebration is not as it was reviewed, or
    /// its new content is refused, nothing is written and this is
    /// `LiturgyCopyRefused` with every such plan.
    pub fn copy_liturgy(
        &self,
        origin: LiturgyOrigin,
        copies: Vec<LiturgyCopy>,
    ) -> impl Future<Output = Result<Vec<MassPlanRecord>, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.copy_liturgy(origin, copies)
        })
    }

    /// A plan's revisions, oldest first, as for a Celebration, each with the
    /// liturgy file it was copied from.
    pub fn mass_plan_history(
        &self,
        id: MassPlanId,
    ) -> impl Future<Output = Result<Vec<MassPlanHistoryEntry>, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.mass_plan_history(id)
        })
    }

    /// Saves an earlier revision's content as a new `restoration` revision,
    /// under the same conflict rule as a save.
    pub fn restore_mass_plan_revision(
        &self,
        revision: RevisionId,
        expected_parent: RevisionId,
    ) -> impl Future<Output = Result<MassPlanRecord, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.restore_mass_plan_revision(revision, expected_parent)
        })
    }

    /// Archives a Celebration with all its plans, writing no revision.
    pub fn archive_celebration(
        &self,
        id: CelebrationId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        let record = PlanRecord::Celebration(id);
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.set_planning_archived(record, true)
        })
    }

    /// Returns an archived Celebration to use. Plans archived on their own
    /// stay archived.
    pub fn unarchive_celebration(
        &self,
        id: CelebrationId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        let record = PlanRecord::Celebration(id);
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.set_planning_archived(record, false)
        })
    }

    /// Permanently deletes an archived Celebration and its revisions, once it
    /// has no plan.
    pub fn delete_celebration(
        &self,
        id: CelebrationId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.delete_celebration(id)
        })
    }

    /// Archives one plan, writing no revision.
    pub fn archive_mass_plan(
        &self,
        id: MassPlanId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        let record = PlanRecord::Plan(id);
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.set_planning_archived(record, true)
        })
    }

    /// Returns a plan archived on its own.
    pub fn unarchive_mass_plan(
        &self,
        id: MassPlanId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        let record = PlanRecord::Plan(id);
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.set_planning_archived(record, false)
        })
    }

    /// Permanently deletes a plan that is archived, by itself or through its
    /// Celebration, with its revisions and identity rows. What it names stays.
    pub fn delete_mass_plan(
        &self,
        id: MassPlanId,
    ) -> impl Future<Output = Result<(), StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.delete_mass_plan(id)
        })
    }

    /// What deleting the record would remove.
    pub fn planning_removal(
        &self,
        record: PlanRecord,
    ) -> impl Future<Output = Result<PlanningRemoval, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.planning_removal(record)
        })
    }

    /// How many plans name the Theme now, as Mass Theme, item Theme or title
    /// Cue.
    pub fn mass_plans_using_theme(
        &self,
        theme: ThemeId,
    ) -> impl Future<Output = Result<usize, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.mass_plans_using_theme(theme)
        })
    }

    /// How many plans were made from the Mass template.
    pub fn mass_plans_from_template(
        &self,
        template: MassTemplateId,
    ) -> impl Future<Output = Result<usize, StorageError>> + use<> {
        worker::submit(self.tx.as_ref(), move |core: &mut Core| {
            core.mass_plans_from_template(template)
        })
    }
}
