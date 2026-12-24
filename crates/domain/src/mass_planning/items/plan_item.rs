//! One item of a Mass plan.

use crate::identity::{ArrangementId, MassItemId, ThemeId};
use crate::mass_planning::items::content::{ItemContent, checked_header};
use crate::mass_planning::plans::{LinkedEntry, LocalContent, LocalCopy, MassPlanError, PlanField};
use crate::mass_planning::templates::{
    CopiedItem, Evaluation, Inclusion, Outcome, Reason, Requirement,
};
use crate::mass_sections::MassItem;
use crate::private_text::PrivateText;
use crate::projected_header::HeaderChoice;

/// Everything a plan item is made of.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanItemParts {
    /// Stable identity.
    pub id: MassItemId,
    /// The operator's name for it, not blank. It is the label of a Hold or
    /// Blackout.
    pub title: PrivateText,
    /// Whether the title is the operator's rather than its template's.
    pub own_title: bool,
    /// Whether the Mass needs it.
    pub requirement: Requirement,
    /// Whether it takes part.
    pub inclusion: Inclusion,
    /// The Theme that replaces the Mass Theme for this item.
    pub theme: Option<ThemeId>,
    /// Whether the operator must look at it again.
    pub needs_review: bool,
    /// What it holds.
    pub content: ItemContent,
}

/// One valid item of a Mass plan.
///
/// Its kind allows its requirement, its automatic result is one the
/// requirement can give, and its content follows the rules of its kind.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanItem {
    parts: PlanItemParts,
}

impl PlanItem {
    /// An item the operator adds to one plan. It is part of the Mass, and what
    /// it needs is asked for until it is filled.
    pub fn added(
        id: MassItemId,
        title: PrivateText,
        content: ItemContent,
    ) -> Result<Self, MassPlanError> {
        let requirement = if content.is_fixed() {
            Requirement::Always
        } else {
            Requirement::Required
        };
        Self::restore(PlanItemParts {
            id,
            title,
            own_title: true,
            requirement,
            inclusion: Inclusion::new(Evaluation {
                outcome: Outcome::Included,
                reason: Reason::Unconditional,
            }),
            theme: None,
            needs_review: false,
            content: content.by_operator(),
        })
    }

    /// The item a new plan makes of a template's.
    pub(in crate::mass_planning) fn from_template(
        copied: &CopiedItem,
    ) -> Result<Self, MassPlanError> {
        let item = copied.item();
        Self::restore(PlanItemParts {
            id: item.id(),
            title: item.title().into(),
            own_title: false,
            requirement: item.requirement().clone(),
            inclusion: copied.inclusion,
            theme: None,
            needs_review: false,
            content: ItemContent::from(item.kind()),
        })
    }

    /// Rebuilds a stored item. Blank optional texts are dropped.
    pub fn restore(parts: PlanItemParts) -> Result<Self, MassPlanError> {
        let id = parts.id;
        if parts.title.is_blank() {
            return Err(MassPlanError::BlankField(PlanField::ItemTitle));
        }
        if !parts.requirement.allowed(parts.content.is_fixed()) {
            return Err(MassPlanError::RequirementNotAllowed(id));
        }
        let automatic = parts.inclusion.automatic();
        let possible = match &parts.requirement {
            Requirement::Conditional(rule) => rule.can_give(automatic),
            _ => {
                automatic.outcome == Outcome::Included && automatic.reason == Reason::Unconditional
            }
        };
        if !possible {
            return Err(MassPlanError::ImpossibleResult(id));
        }
        Ok(Self {
            parts: PlanItemParts {
                content: parts.content.checked(id)?,
                ..parts
            },
        })
    }

    /// Everything it is made of.
    pub fn parts(&self) -> &PlanItemParts {
        &self.parts
    }

    /// Stable identity.
    pub fn id(&self) -> MassItemId {
        self.parts.id
    }

    /// The operator's name for it.
    pub fn title(&self) -> &PrivateText {
        &self.parts.title
    }

    /// Whether the title is the operator's rather than its template's.
    pub fn own_title(&self) -> bool {
        self.parts.own_title
    }

    /// Whether the Mass needs it.
    pub fn requirement(&self) -> &Requirement {
        &self.parts.requirement
    }

    /// Whether it takes part.
    pub fn inclusion(&self) -> Inclusion {
        self.parts.inclusion
    }

    /// The Theme override.
    pub fn theme(&self) -> Option<ThemeId> {
        self.parts.theme
    }

    /// Whether the operator must look at it again.
    pub fn needs_review(&self) -> bool {
        self.parts.needs_review
    }

    /// What it holds.
    pub fn content(&self) -> &ItemContent {
        &self.parts.content
    }

    /// The header choice of a response or the Responsorial Psalm; no other
    /// item has one.
    pub fn header(&self) -> Option<&HeaderChoice> {
        match self.content() {
            ItemContent::Psalm { header, .. } | ItemContent::Response { header, .. } => {
                Some(header)
            }
            _ => None,
        }
    }

    /// The Arrangement of a Song, also when the item has its own copy.
    pub fn arrangement(&self) -> Option<ArrangementId> {
        match self.content() {
            ItemContent::Song(content) => content.song.as_ref()?.arrangement(),
            _ => None,
        }
    }

    /// The Library entry it links.
    pub fn linked_entry(&self) -> Option<LinkedEntry> {
        match self.content() {
            ItemContent::Response { source, .. } => source.entry().map(LinkedEntry::Response),
            ItemContent::GeneralPresentation { source, .. } => {
                source.entry().map(LinkedEntry::Presentation)
            }
            _ => None,
        }
    }

    /// Its copy of the linked entry's content, when it has been changed for
    /// this Mass.
    pub fn local(&self) -> Option<LocalCopy> {
        use crate::mass_planning::items::EntrySource::Changed;
        match self.content() {
            ItemContent::Response {
                source: Changed { base, content, .. },
                ..
            } => Some(LocalCopy {
                base: *base,
                content: LocalContent::Response(content.clone()),
            }),
            ItemContent::GeneralPresentation {
                source: Changed { base, content, .. },
                ..
            } => Some(LocalCopy {
                base: *base,
                content: LocalContent::Presentation(content.clone()),
            }),
            _ => None,
        }
    }

    /// The entry whose bound revision it shows.
    pub(in crate::mass_planning) fn follows(&self) -> Option<LinkedEntry> {
        self.linked_entry().filter(|_| self.local().is_none())
    }

    /// Whether it is a Reading or the Responsorial Psalm.
    pub(in crate::mass_planning) fn is_reading(&self) -> bool {
        matches!(
            self.content(),
            ItemContent::Reading { .. } | ItemContent::Psalm { .. }
        )
    }

    /// Refuses another title or other content than `before`, the same item
    /// before a section edit.
    pub(in crate::mass_planning) fn check_unchanged(
        &self,
        before: &Self,
    ) -> Result<(), MassPlanError> {
        if !self.content().same_kind(before.content()) {
            return Err(MassPlanError::KindChanged(self.id()));
        }
        let own = |item: &Self| (item.title().clone(), item.own_title());
        if own(self) != own(before) || self.content() != before.content() {
            return Err(MassPlanError::ContentChanged(self.id()));
        }
        Ok(())
    }

    /// Replaces the content with other content of the same kind.
    pub(in crate::mass_planning) fn set_content(
        &mut self,
        content: ItemContent,
    ) -> Result<(), MassPlanError> {
        if !content.same_kind(self.content()) {
            return Err(MassPlanError::ContentNotAllowed(self.id()));
        }
        self.parts.content = content.checked(self.id())?;
        Ok(())
    }

    /// Replaces or drops the copy of an item that links an entry.
    pub(in crate::mass_planning) fn set_local(
        &mut self,
        local: Option<LocalCopy>,
    ) -> Result<(), MassPlanError> {
        let content = match (self.content(), local) {
            (
                ItemContent::Response {
                    header,
                    chosen,
                    source,
                },
                local,
            ) => {
                let copy = match local {
                    None => Some(None),
                    Some(LocalCopy {
                        base,
                        content: LocalContent::Response(content),
                    }) => Some(Some((base, content))),
                    Some(_) => None,
                };
                copy.and_then(|copy| source.with_copy(copy))
                    .map(|source| ItemContent::Response {
                        header: header.clone(),
                        chosen: *chosen,
                        source,
                    })
            }
            (ItemContent::GeneralPresentation { context, source }, local) => {
                let copy = match local {
                    None => Some(None),
                    Some(LocalCopy {
                        base,
                        content: LocalContent::Presentation(content),
                    }) => Some(Some((base, content))),
                    Some(_) => None,
                };
                copy.and_then(|copy| source.with_copy(copy)).map(|source| {
                    ItemContent::GeneralPresentation {
                        context: context.clone(),
                        source,
                    }
                })
            }
            _ => None,
        };
        self.set_content(content.ok_or(MassPlanError::ContentNotAllowed(self.id()))?)
    }

    pub(in crate::mass_planning) fn set_header(
        &mut self,
        choice: HeaderChoice,
    ) -> Result<(), MassPlanError> {
        let id = self.id();
        match &mut self.parts.content {
            ItemContent::Psalm { header, .. } | ItemContent::Response { header, .. } => {
                *header = checked_header(choice)?;
                Ok(())
            }
            _ if choice == HeaderChoice::Inherit => Ok(()),
            _ => Err(MassPlanError::HeaderNotAllowed(id)),
        }
    }

    /// Renames it for the operator.
    pub(in crate::mass_planning) fn set_title(
        &mut self,
        title: PrivateText,
    ) -> Result<(), MassPlanError> {
        if title.is_blank() {
            return Err(MassPlanError::BlankField(PlanField::ItemTitle));
        }
        self.parts.own_title |= title != self.parts.title;
        self.parts.title = title;
        Ok(())
    }

    pub(in crate::mass_planning) fn set_theme(&mut self, theme: Option<ThemeId>) {
        self.parts.theme = theme;
    }

    pub(in crate::mass_planning) fn set_needs_review(&mut self, needs_review: bool) {
        self.parts.needs_review = needs_review;
    }

    pub(in crate::mass_planning) fn set_inclusion(&mut self, inclusion: Inclusion) {
        self.parts.inclusion = inclusion;
    }

    /// The same item under another identity.
    pub(in crate::mass_planning) fn with_id(&self, id: MassItemId) -> Self {
        let mut copy = self.clone();
        copy.parts.id = id;
        copy
    }
}

impl MassItem for PlanItem {
    fn id(&self) -> MassItemId {
        self.parts.id
    }
}
