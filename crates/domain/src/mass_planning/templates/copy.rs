//! Copying a template into an independent Mass structure (Decision 78).

use std::fmt;

use crate::identity::{EntityId, MassItemId, MassTemplateId, RevisionId};
use crate::mass_planning::templates::model::{MassTemplate, Requirement, TemplateItem};
use crate::mass_planning::templates::rules::{
    CelebrationContext, Evaluation, Inclusion, Outcome, Reason,
};
use crate::mass_sections::{MassItem, MassSections};

/// One copied item and its result for the Celebration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CopiedItem {
    item: TemplateItem,
    /// Whether it takes part; the operator may override.
    pub inclusion: Inclusion,
}

impl CopiedItem {
    /// An item of a copy: rebuilds a stored one, or adds one to a plan.
    pub fn new(item: TemplateItem, inclusion: Inclusion) -> Self {
        Self { item, inclusion }
    }

    /// The item's content, under its new identity.
    pub fn item(&self) -> &TemplateItem {
        &self.item
    }

    /// The new identity.
    pub fn id(&self) -> MassItemId {
        self.item.id()
    }
}

impl MassItem for CopiedItem {
    fn id(&self) -> MassItemId {
        self.item.id()
    }
}

/// A Mass structure copied from a template. It shares nothing with its source;
/// the provenance names it and never synchronizes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CopiedStructure {
    /// The source template.
    pub template: MassTemplateId,
    /// The source revision.
    pub revision: RevisionId,
    /// The default Response header.
    pub response_header: Option<String>,
    /// The default Responsorial Psalm header.
    pub psalm_header: Option<String>,
    /// The copied sections and items.
    pub sections: MassSections<CopiedItem>,
}

impl MassTemplate {
    /// Copies this template for a Celebration.
    ///
    /// Every section and item takes a new identity from `new_id`. An identity
    /// the template already uses, or one offered twice, is refused.
    pub fn instantiate(
        &self,
        context: CelebrationContext,
        new_id: impl FnMut() -> EntityId,
    ) -> Result<CopiedStructure, InstantiateError> {
        let sections = self
            .sections
            .copy_with(new_id, |source, id| {
                let automatic = match source.requirement() {
                    Requirement::Conditional(rule) => rule.evaluate(context),
                    _ => Evaluation {
                        outcome: Outcome::Included,
                        reason: Reason::Unconditional,
                    },
                };
                CopiedItem::new(source.with_id(id), Inclusion::new(automatic))
            })
            .map_err(InstantiateError::DuplicateIdentity)?;
        Ok(CopiedStructure {
            template: self.id,
            revision: self.revision,
            response_header: self.details.response_header.clone(),
            psalm_header: self.details.psalm_header.clone(),
            sections,
        })
    }
}

/// Why a template could not be copied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstantiateError {
    /// The identity source offered an identity already in use.
    DuplicateIdentity(EntityId),
}

impl fmt::Display for InstantiateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateIdentity(id) => write!(f, "identity {id} is already in use"),
        }
    }
}

impl std::error::Error for InstantiateError {}
