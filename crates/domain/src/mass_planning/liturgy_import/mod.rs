//! Liturgy import: the typed document of the readings and responses prepared
//! outside Ordo for one Celebration, its whole-document validation, and its
//! review beside the Mass plans it is for.
//!
//! The domain never sees JSON, ZIP or files. Nothing here changes a Mass plan;
//! a settled review gives the plans' new content.

mod apply;
mod document;
mod matching;
mod review;
mod validate;
mod words;

pub use apply::LiturgyApplyError;
pub use document::{
    EntryLanguage, ImportReading, ImportResponse, LiturgyCelebration, LiturgyDocument, Named,
    ResponsePlace,
};
pub use review::{
    Answer, CelebrationMatch, Decision, DroppedChoice, EntryReview, LanguageQuestion,
    LiturgyChoices, LiturgyReview, Outcome, PlanReview, Question, Reason, Slot, Target,
    UnusedEntry,
};
pub use validate::{EntryPlace, LiturgyProblem, validate_liturgy};
pub use words::{ItemWords, Part};
