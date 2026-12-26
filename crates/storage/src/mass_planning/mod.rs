//! Celebrations and Mass plans: their records and linear revision chains
//! (Decisions 2, 140 and 141).
//!
//! A record's current state is its revision without a child. A plan's
//! Celebration is fixed on its row; everything else is revision content. Every
//! write is one immediate transaction, and saving a Celebration never writes a
//! plan.

mod api;
mod archive;
mod celebration_content;
mod celebrations;
#[cfg(test)]
mod frozen_tests;
mod item_content;
mod liturgy_copy;
mod plan_content;
mod plan_identities;
mod plan_read;
mod plan_write;
pub(crate) mod rows;
mod steps;

use domain::identity::{CelebrationId, HistorySessionId, MassPlanId, RevisionId, Timestamp};
use domain::mass_planning::{
    Celebration, EntryRevisions, HydrateReservedPlan, MassPlan, PlanDetails, PlanItem, Schedule,
    TemplateProvenance, TitleCue,
};
use domain::mass_sections::MassSections;
use domain::revisions::RevisionKind;

use crate::StorageError;

pub use liturgy_copy::{DamagedOrigin, LiturgyCopy, LiturgyOrigin};
pub use steps::{MadeInStep, MassPlanReuse, ReuseInto, ReusedMassPlans};

/// What permanently deleting one record would remove, for the confirmation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlanningRemoval {
    /// Its saved revisions.
    pub revisions: usize,
}

/// One stored Celebration in its current state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CelebrationRecord {
    pub celebration: Celebration,
    pub created_at: Timestamp,
    /// When the current content was saved.
    pub edited_at: Timestamp,
}

/// A Celebration whose current state cannot be read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DamagedCelebration {
    pub id: CelebrationId,
    pub error: StorageError,
    pub archived: bool,
    /// `None` when there is no single current revision with a readable time.
    pub edited_at: Option<Timestamp>,
}

/// Every stored Celebration, ordered by creation time and identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CelebrationList {
    pub celebrations: Vec<CelebrationRecord>,
    /// Celebrations left out of `celebrations` because they are damaged.
    pub damaged: Vec<DamagedCelebration>,
}

/// What one plan revision saves.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassPlanContent {
    pub schedule: Schedule,
    /// Stored as the language's display name.
    pub language: String,
    pub details: PlanDetails,
    pub template: Option<TemplateProvenance>,
    pub title_cue: TitleCue,
    pub sections: MassSections<PlanItem>,
    /// The bound revision of each Library entry the items follow.
    pub bindings: EntryRevisions,
}

impl From<&MassPlan> for MassPlanContent {
    fn from(plan: &MassPlan) -> Self {
        Self {
            schedule: plan.schedule(),
            language: plan.language().to_owned(),
            details: plan.details().clone(),
            template: plan.template(),
            title_cue: plan.title_cue().clone(),
            sections: plan.sections().clone(),
            bindings: plan.bindings().clone(),
        }
    }
}

/// One stored Mass plan in its current state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassPlanRecord {
    pub plan: MassPlan,
    pub created_at: Timestamp,
    /// When the current content was saved.
    pub edited_at: Timestamp,
}

/// A plan whose current state, or whose Celebration, cannot be read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DamagedMassPlan {
    pub id: MassPlanId,
    /// `None` when the plan's row does not name one.
    pub celebration: Option<CelebrationId>,
    /// Whether it was archived on its own.
    pub archived: bool,
    /// The plan's own damage, or its Celebration's.
    pub error: StorageError,
    pub edited_at: Option<Timestamp>,
}

/// Every stored plan, ordered by creation time and identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassPlanList {
    pub plans: Vec<MassPlanRecord>,
    /// Plans left out of `plans` because they are damaged.
    pub damaged: Vec<DamagedMassPlan>,
    /// The section and item identities every plan has ever used, for
    /// `MassPlans::hydrate`.
    pub reserved: Vec<HydrateReservedPlan>,
}

/// Every Celebration and plan, read at one moment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassPlanningList {
    pub celebrations: CelebrationList,
    pub plans: MassPlanList,
}

/// One saved state in a history.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanningRevision<C> {
    pub content: C,
    /// The revision before it; `None` for the creation revision.
    pub parent: Option<RevisionId>,
    pub kind: RevisionKind,
    /// The History session an `Edit` revision belongs to.
    pub session: Option<HistorySessionId>,
    /// The revision a `Restoration` brought back.
    pub restored_from: Option<RevisionId>,
    pub created_at: Timestamp,
}

/// One place in a history, readable or damaged.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanningHistoryEntry<C> {
    pub id: RevisionId,
    /// `None` when the stored time cannot be read.
    pub created_at: Option<Timestamp>,
    /// The saved state, or why it cannot be read or restored.
    pub revision: Result<PlanningRevision<C>, StorageError>,
}

/// One place in a Mass plan's history: a [`PlanningHistoryEntry`] with its
/// origin.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassPlanHistoryEntry {
    pub id: RevisionId,
    /// `None` when the stored time cannot be read.
    pub created_at: Option<Timestamp>,
    /// The saved state, or why it cannot be read or restored.
    pub revision: Result<PlanningRevision<MassPlanContent>, StorageError>,
    /// The liturgy file it was copied from; `None` for any other revision.
    pub origin: Result<Option<LiturgyOrigin>, DamagedOrigin>,
}

#[cfg(test)]
mod tests {
    #[test]
    fn sql_is_never_built_from_strings() {
        let sources = [
            ("archive.rs", include_str!("archive.rs")),
            (
                "celebration_content.rs",
                include_str!("celebration_content.rs"),
            ),
            ("celebrations.rs", include_str!("celebrations.rs")),
            ("liturgy_copy.rs", include_str!("liturgy_copy.rs")),
            ("plan_content.rs", include_str!("plan_content.rs")),
            ("plan_identities.rs", include_str!("plan_identities.rs")),
            ("plan_read.rs", include_str!("plan_read.rs")),
            ("plan_write.rs", include_str!("plan_write.rs")),
            ("rows.rs", include_str!("rows.rs")),
            ("steps.rs", include_str!("steps.rs")),
        ];
        for (name, text) in sources {
            for needle in ["format!", "execute_batch", "concat!", "push_str"] {
                assert!(!text.contains(needle), "{name} contains {needle}");
            }
        }
    }
}
