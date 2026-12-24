//! One item of a Mass plan.

use crate::identity::{ArrangementId, MassItemId, ThemeId};
use crate::mass_planning::plans::error::{MassPlanError, PlanField};
use crate::mass_planning::plans::links::{LinkedEntry, LocalContent, LocalCopy};
use crate::mass_planning::templates::{
    CopiedItem, Inclusion, Outcome, ReadingRole, Reason, Requirement, TemplateItem,
    TemplateItemKind,
};
use crate::mass_sections::MassItem;
use crate::projected_header::HeaderChoice;

/// What fills a slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Filling {
    /// The Song of a Song slot.
    Arrangement(ArrangementId),
    /// The content of a Reading slot. At least one part is present and
    /// neither is blank. Judging a partial Reading is T3.13.
    Reading {
        /// Where it is from, as authored.
        reference: Option<String>,
        /// The text, as authored.
        text: Option<String>,
    },
}

/// The parts of a stored item besides its copied content.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PlanItemState {
    /// What fills the slot.
    pub filling: Option<Filling>,
    /// The Theme that replaces the Mass Theme for this item.
    pub theme: Option<ThemeId>,
    /// The header choice.
    pub header: HeaderChoice,
    /// Whether the operator must look at it again.
    pub needs_review: bool,
    /// Its own copy of the linked entry's content, for this Mass.
    pub local: Option<LocalCopy>,
}

/// One valid item of a Mass plan.
///
/// The automatic result is one its requirement can give, a filling matches
/// the kind of slot, a copy matches the kind of entry it links, and only responses, prayers and the Responsorial Psalm
/// choose a header other than the plan's.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanItem {
    copied: CopiedItem,
    state: PlanItemState,
}

impl PlanItem {
    /// An item with nothing filled or overridden.
    pub fn new(copied: CopiedItem) -> Result<Self, MassPlanError> {
        let automatic = copied.inclusion.automatic();
        let possible = match copied.item().requirement() {
            Requirement::Conditional(rule) => rule.can_give(automatic),
            _ => {
                automatic.outcome == Outcome::Included && automatic.reason == Reason::Unconditional
            }
        };
        if !possible {
            return Err(MassPlanError::ImpossibleResult(copied.id()));
        }
        Ok(Self {
            copied,
            state: PlanItemState::default(),
        })
    }

    /// Rebuilds a stored item.
    pub fn restore(copied: CopiedItem, state: PlanItemState) -> Result<Self, MassPlanError> {
        let mut item = Self::new(copied)?;
        item.set_filling(state.filling)?;
        item.set_header(state.header)?;
        item.set_local(state.local)?;
        item.state.theme = state.theme;
        item.state.needs_review = state.needs_review;
        Ok(item)
    }

    /// Stable identity.
    pub fn id(&self) -> MassItemId {
        self.copied.id()
    }

    /// The copied content and inclusion.
    pub fn copied(&self) -> &CopiedItem {
        &self.copied
    }

    /// The title, requirement and kind.
    pub fn item(&self) -> &TemplateItem {
        self.copied.item()
    }

    /// Whether it takes part.
    pub fn inclusion(&self) -> Inclusion {
        self.copied.inclusion
    }

    /// What fills the slot.
    pub fn filling(&self) -> Option<&Filling> {
        self.state.filling.as_ref()
    }

    /// The Theme override.
    pub fn theme(&self) -> Option<ThemeId> {
        self.state.theme
    }

    /// The header choice.
    pub fn header(&self) -> &HeaderChoice {
        &self.state.header
    }

    /// Whether the operator must look at it again.
    pub fn needs_review(&self) -> bool {
        self.state.needs_review
    }

    /// The Library entry it links.
    pub fn linked_entry(&self) -> Option<LinkedEntry> {
        match self.item().kind() {
            TemplateItemKind::ResponsePrayer { entry } => Some(LinkedEntry::Response(*entry)),
            TemplateItemKind::GeneralPresentation { entry } => {
                Some(LinkedEntry::Presentation(*entry))
            }
            _ => None,
        }
    }

    /// Its copy for this Mass, when it has been changed.
    pub fn local(&self) -> Option<&LocalCopy> {
        self.state.local.as_ref()
    }

    /// The entry whose bound revision it shows.
    pub(super) fn follows(&self) -> Option<LinkedEntry> {
        match self.state.local {
            Some(_) => None,
            None => self.linked_entry(),
        }
    }

    pub(super) fn set_local(&mut self, local: Option<LocalCopy>) -> Result<(), MassPlanError> {
        self.state.local = match local {
            None => None,
            Some(LocalCopy { base, content }) => {
                let fits = matches!(
                    (&content, self.linked_entry()),
                    (LocalContent::Response(_), Some(LinkedEntry::Response(_)))
                        | (
                            LocalContent::Presentation(_),
                            Some(LinkedEntry::Presentation(_))
                        )
                );
                if !fits {
                    return Err(MassPlanError::ContentNotAllowed(self.id()));
                }
                let content = content.checked().map_err(MassPlanError::Content)?;
                Some(LocalCopy { base, content })
            }
        };
        Ok(())
    }

    /// Whether it is a slot each plan fills.
    pub(super) fn is_slot(&self) -> bool {
        matches!(
            self.item().kind(),
            TemplateItemKind::SongSlot { .. } | TemplateItemKind::ReadingSlot { .. }
        )
    }

    /// Whether it is a Reading slot, of any role.
    pub(super) fn is_reading(&self) -> bool {
        matches!(self.item().kind(), TemplateItemKind::ReadingSlot { .. })
    }

    pub(super) fn set_filling(&mut self, filling: Option<Filling>) -> Result<(), MassPlanError> {
        match (&filling, self.item().kind()) {
            (None, _) => {}
            (Some(Filling::Arrangement(_)), TemplateItemKind::SongSlot { .. }) => {}
            (Some(Filling::Reading { reference, text }), TemplateItemKind::ReadingSlot { .. }) => {
                if reference.is_none() && text.is_none() {
                    return Err(MassPlanError::EmptyReading);
                }
                if reference
                    .as_ref()
                    .is_some_and(|part| part.trim().is_empty())
                {
                    return Err(MassPlanError::BlankField(PlanField::ReadingReference));
                }
                if text.as_ref().is_some_and(|part| part.trim().is_empty()) {
                    return Err(MassPlanError::BlankField(PlanField::ReadingText));
                }
            }
            _ => return Err(MassPlanError::FillingNotAllowed(self.id())),
        }
        self.state.filling = filling;
        Ok(())
    }

    pub(super) fn set_header(&mut self, header: HeaderChoice) -> Result<(), MassPlanError> {
        let takes_header = matches!(
            self.item().kind(),
            TemplateItemKind::ResponsePrayer { .. }
                | TemplateItemKind::ReadingSlot {
                    role: ReadingRole::ResponsorialPsalm
                }
        );
        if header != HeaderChoice::Inherit && !takes_header {
            return Err(MassPlanError::HeaderNotAllowed(self.id()));
        }
        if matches!(&header, HeaderChoice::Own(text) if text.trim().is_empty()) {
            return Err(MassPlanError::BlankField(PlanField::HeaderText));
        }
        self.state.header = header;
        Ok(())
    }

    pub(super) fn set_theme(&mut self, theme: Option<ThemeId>) {
        self.state.theme = theme;
    }

    pub(super) fn set_needs_review(&mut self, needs_review: bool) {
        self.state.needs_review = needs_review;
    }

    pub(super) fn set_inclusion(&mut self, inclusion: Inclusion) {
        self.copied.inclusion = inclusion;
    }

    /// The same item under another identity.
    pub(super) fn with_id(&self, id: MassItemId) -> Self {
        Self {
            copied: CopiedItem::new(self.item().with_id(id), self.inclusion()),
            state: self.state.clone(),
        }
    }
}

impl MassItem for PlanItem {
    fn id(&self) -> MassItemId {
        self.copied.id()
    }
}
