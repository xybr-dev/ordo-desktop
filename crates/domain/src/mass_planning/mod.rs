//! The Mass Planning Module: Mass templates for now; Celebrations and Mass
//! plans arrive with T3.6.
//!
//! The module is pure. Callers pass identities and revisions in; it reads no
//! clock, draws no randomness, and performs no I/O.

mod interface;
mod templates;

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
