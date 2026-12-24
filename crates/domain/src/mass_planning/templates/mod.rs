//! The Mass template: a reusable, language-specific starting structure.

mod copy;
mod model;
mod ranking;
mod rules;

pub use copy::{CopiedItem, CopiedStructure, InstantiateError};
pub use model::{
    MassTemplate, MassTemplateDraft, ReadingRole, Requirement, TemplateDetails, TemplateItem,
    TemplateItemError, TemplateItemKind,
};
pub(super) use ranking::rank;
pub use ranking::{RankReason, RankedTemplate, Ranking};
pub use rules::{
    CelebrationContext, ConditionalRule, EmptyRule, Evaluation, Inclusion, LiturgicalDay, Outcome,
    Override, Reason, RuleMode, Season,
};
