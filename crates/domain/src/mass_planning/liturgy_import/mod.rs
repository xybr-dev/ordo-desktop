//! Liturgy import: the typed document of the readings and responses prepared
//! outside Ordo for one Celebration, and its whole-document validation.
//!
//! The domain never sees JSON, ZIP or files. Nothing here compares a document
//! with a Mass plan or changes one.

mod document;
mod validate;

pub use document::{
    EntryLanguage, EntryRole, ImportReading, ImportResponse, LiturgyCelebration, LiturgyDocument,
    ResponsePlace,
};
pub use validate::{EntryPlace, LiturgyField, LiturgyProblem, validate_liturgy};
