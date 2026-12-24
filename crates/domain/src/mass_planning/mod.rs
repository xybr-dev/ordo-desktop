//! The Mass Planning Module: Mass templates, Celebrations and Mass plans.
//!
//! The module is pure. Callers pass identities and revisions in; it reads no
//! clock, draws no randomness, and performs no I/O.

mod celebrations;
mod interface;
mod plans;
mod templates;

pub use celebrations::{Celebration, CelebrationDetails, HydrateCelebration, LiturgicalColor};
pub use plans::{
    CelebrationGroup, Derivation, DerivationSummary, EntryFacts, EntryRevisions, Filling, Finding,
    HeaderChoice, HydratePlan, HydrateReservedPlan, LinkState, LinkedEntry, LocalContent,
    LocalCopy, MassGroups, MassPlan, MassPlanError, MassPlans, NewPlan, NewText, NotCopied,
    ParishDefaults, PlanDetails, PlanField, PlanHydrationError, PlanItem, PlanItemState,
    PlanRecord, Schedule, ScheduleError, TemplateProvenance, TitleAppearance, TitleCue,
};

pub use interface::{
    HydrateReserved, HydrateTemplate, HydrationError, MassTemplateError, MassTemplates,
    TemplateField,
};
pub use templates::{
    CelebrationContext, ConditionalRule, CopiedItem, CopiedStructure, EmptyRule, Evaluation,
    Inclusion, InstantiateError, LiturgicalDay, MassTemplate, MassTemplateDraft, Outcome, Override,
    RankReason, RankedTemplate, Ranking, ReadingRole, Reason, Requirement, RuleMode, Season,
    TemplateDetails, TemplateItem, TemplateItemError, TemplateItemKind,
};
