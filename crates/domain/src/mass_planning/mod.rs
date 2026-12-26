//! The Mass Planning Module: Mass templates, Celebrations and Mass plans.
//!
//! The module is pure. Callers pass identities and revisions in; it reads no
//! clock, draws no randomness, and performs no I/O.

mod celebrations;
mod cue_flattening;
mod interface;
mod items;
pub mod liturgy_import;
mod plans;
mod readiness;
mod templates;
mod theme_resolution;

pub use celebrations::{Celebration, CelebrationDetails, HydrateCelebration, LiturgicalColor};
pub use cue_flattening::{
    CueOutput, CuePart, CuePlace, LibraryContent, LibrarySong, Loaded, PlanCue, Projected,
    ProjectedText, SlidePosition, UnavailableReason,
};
pub use items::{
    ChosenSong, CueContent, EntrySource, Identification, ItemContent, PlanItem, PlanItemParts,
    PsalmContent, PsalmVerse, ReadingContent, ReadingExchanges, SequenceCue, SongContent, SongCopy,
};
pub use plans::{
    CelebrationGroup, CelebrationReview, Derivation, DerivationSummary, EntryFacts, EntryRevisions,
    Finding, Gap, HeaderChoice, HydratePlan, HydrateReservedPlan, LinkState, LinkedEntry,
    LocalContent, LocalCopy, MassDefaults, MassDefaultsError, MassGroups, MassPlan, MassPlanError,
    MassPlans, MassReview, NewChoir, NewPlan, NewText, NewValue, NotCopied, OnLocalContent,
    ParishDefaults, PlanDetails, PlanField, PlanHydrationError, PlanRecord, PlanReuse,
    ReuseSummary, ReuseTarget, RuleChange, Schedule, ScheduleError, SharedField, ShownArrangement,
    SuggestedNames, TemplateProvenance, TitleAppearance, TitleCue,
};

pub use readiness::{
    LibrarySource, PictureCheck, Readiness, ReadinessCause, ReadinessChecks, ReadinessCounts,
    ReadinessFinding, ReadinessGroup, ReadinessOwner, ReadinessSources, ReadinessState, SlideCheck,
    ThemeCheck, ThemeProblem, Unchecked,
};

pub use theme_resolution::{OverrideReview, ShownTheme, ThemeOwner, ThemeSource, ThemeState};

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
