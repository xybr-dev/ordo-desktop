//! Mass plans: the preparation for one scheduled Mass of a Celebration.

mod celebration_review;
mod content_edit;
mod create;
mod defaults;
mod derive;
mod edit;
mod error;
mod findings;
mod hydrate;
mod index;
mod library;
mod links;
mod model;
mod reuse_step;

pub use celebration_review::{CelebrationReview, MassReview, RuleChange, SharedField};
pub use content_edit::{OnLocalContent, ShownArrangement};
pub use defaults::{MassDefaults, MassDefaultsError, SuggestedNames};
pub use derive::{Derivation, DerivationSummary, NotCopied};
pub use error::{MassPlanError, PlanField, PlanHydrationError, PlanRecord, ScheduleError};
pub use findings::{Finding, Gap};
pub use hydrate::{HydratePlan, HydrateReservedPlan};
pub use index::{CelebrationGroup, MassGroups};

pub use crate::projected_header::HeaderChoice;
pub use library::MassPlans;
pub use links::{EntryFacts, EntryRevisions, LinkState, LinkedEntry, LocalContent, LocalCopy};
pub use model::{
    MassPlan, NewChoir, NewPlan, NewText, NewValue, ParishDefaults, PlanDetails, Schedule,
    TemplateProvenance, TitleAppearance, TitleCue,
};
pub use reuse_step::{PlanReuse, ReuseSummary, ReuseTarget};
