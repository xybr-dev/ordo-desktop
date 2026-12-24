//! Mass plans: the preparation for one scheduled Mass of a Celebration.

mod create;
mod derive;
mod edit;
mod error;
mod findings;
mod hydrate;
mod index;
mod item;
mod library;
mod links;
mod model;

pub use derive::{Derivation, DerivationSummary, NotCopied};
pub use error::{MassPlanError, PlanField, PlanHydrationError, PlanRecord, ScheduleError};
pub use findings::Finding;
pub use hydrate::{HydratePlan, HydrateReservedPlan};
pub use index::{CelebrationGroup, MassGroups};
pub use item::{Filling, PlanItem, PlanItemState};

pub use crate::projected_header::HeaderChoice;
pub use library::MassPlans;
pub use links::{EntryFacts, EntryRevisions, LinkState, LinkedEntry, LocalContent, LocalCopy};
pub use model::{
    MassPlan, NewPlan, NewText, ParishDefaults, PlanDetails, Schedule, TemplateProvenance,
    TitleAppearance, TitleCue,
};
