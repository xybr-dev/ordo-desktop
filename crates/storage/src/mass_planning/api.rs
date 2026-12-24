//! The Celebration and Mass plan operations of [`Storage`].

use std::future::Future;

use domain::identity::{
    CelebrationId, HistorySessionId, MassPlanId, MassTemplateId, RevisionId, ThemeId,
};
use domain::mass_planning::CelebrationDetails;

use super::{
    CelebrationList, CelebrationRecord, MassPlanContent, MassPlanList, MassPlanRecord,
    PlanningHistoryEntry,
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

    /// A plan's revisions, oldest first, as for a Celebration.
    pub fn mass_plan_history(
        &self,
        id: MassPlanId,
    ) -> impl Future<Output = Result<Vec<PlanningHistoryEntry<MassPlanContent>>, StorageError>> + use<>
    {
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
