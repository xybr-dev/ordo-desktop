//! The Mass plan and the values it is made of.

use crate::civil::{CivilDate, CivilTime};
use crate::identity::{
    CelebrationId, ChoirId, MassItemId, MassPlanId, MassTemplateId, RevisionId, ThemeId,
};
use crate::mass_planning::plans::error::{MassPlanError, PlanField, ScheduleError};
use crate::mass_planning::plans::item::PlanItem;
use crate::mass_planning::plans::links::{EntryRevisions, LocalContent, LocalCopy};
use crate::mass_planning::templates::{ReadingRole, TemplateItemKind};
use crate::mass_sections::MassSections;
use crate::projected_header::HeaderChoice;
use crate::song_library::ArchiveState;
use crate::themes::Background;

/// When a Mass is scheduled (Decision 85).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Schedule {
    /// The local date the Mass is held.
    pub date: CivilDate,
    /// The local start time.
    pub time: CivilTime,
    /// The operator's confirmation that it is an Anticipated Mass.
    pub anticipated: bool,
}

impl Schedule {
    /// Whether it may belong to a Celebration on `celebration`: that date, or
    /// the preceding day confirmed as Anticipated.
    pub(super) fn check(self, celebration: CivilDate) -> Result<(), ScheduleError> {
        let preceding = celebration.previous() == Some(self.date);
        match (self.date == celebration, preceding, self.anticipated) {
            (true, _, false) | (_, true, true) => Ok(()),
            (true, _, true) => Err(ScheduleError::AnticipatedOnTheDay),
            (_, true, false) => Err(ScheduleError::PrecedingDayUnconfirmed),
            _ => Err(ScheduleError::OtherDay),
        }
    }
}

/// The editable description of a plan besides its schedule and structure.
///
/// Text that is present is not blank.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PlanDetails {
    /// The assigned Choir.
    pub choir: Option<ChoirId>,
    /// Who presides.
    pub presider: Option<String>,
    /// Where it is held.
    pub location: Option<String>,
    /// Private preparation notes.
    pub notes: Option<String>,
    /// The Mass Theme.
    pub theme: Option<ThemeId>,
    /// Default projected Response header.
    pub response_header: Option<String>,
    /// Default projected Responsorial Psalm header.
    pub psalm_header: Option<String>,
}

impl PlanDetails {
    pub(super) fn check(&self) -> Result<(), MassPlanError> {
        check_texts(&[
            (PlanField::Presider, &self.presider),
            (PlanField::Location, &self.location),
            (PlanField::Notes, &self.notes),
            (PlanField::ResponseHeader, &self.response_header),
            (PlanField::PsalmHeader, &self.psalm_header),
        ])
    }
}

/// The Parish values a new plan starts with. The plan keeps no link to them
/// (Decision 89).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ParishDefaults {
    /// The Default Presider.
    pub presider: Option<String>,
    /// The Default Mass location.
    pub location: Option<String>,
}

impl ParishDefaults {
    pub(super) fn check(&self) -> Result<(), MassPlanError> {
        check_texts(&[
            (PlanField::Presider, &self.presider),
            (PlanField::Location, &self.location),
        ])
    }
}

fn check_texts(texts: &[(PlanField, &Option<String>)]) -> Result<(), MassPlanError> {
    for (field, text) in texts {
        if text.as_ref().is_some_and(|text| text.trim().is_empty()) {
            return Err(MassPlanError::BlankField(*field));
        }
    }
    Ok(())
}

/// The template revision a plan was made from. It never synchronizes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TemplateProvenance {
    /// The template.
    pub template: MassTemplateId,
    /// Its revision.
    pub revision: RevisionId,
}

/// How the Celebration-title Cue looks.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum TitleAppearance {
    /// The Mass Theme.
    #[default]
    Inherit,
    /// Another Theme.
    Theme(ThemeId),
    /// The Mass Theme with this image as its background (Decision 255). Only
    /// an image background is accepted.
    Background(Background),
}

/// The Celebration-title Cue before the first section. It is not an item.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TitleCue {
    /// Whether it is presented.
    pub enabled: bool,
    /// The plan's own title; `None` shows the Celebration's.
    pub title: Option<String>,
    /// How it looks.
    pub appearance: TitleAppearance,
}

impl TitleCue {
    pub(super) fn check(&self) -> Result<(), MassPlanError> {
        check_texts(&[(PlanField::CueTitle, &self.title)])?;
        if matches!(
            self.appearance,
            TitleAppearance::Background(Background::Solid(_))
        ) {
            return Err(MassPlanError::TitleBackgroundNotImage);
        }
        Ok(())
    }
}

impl Default for TitleCue {
    fn default() -> Self {
        Self {
            enabled: true,
            title: None,
            appearance: TitleAppearance::Inherit,
        }
    }
}

/// What a new plan does with a text its way of creation would give it: the
/// Parish default or the source's.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum NewText {
    /// Take that one.
    #[default]
    Keep,
    /// Use this one instead, possibly none. Present text is not blank.
    Set(Option<String>),
}

/// What the caller gives every new plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NewPlan {
    /// Identity of the new plan.
    pub id: MassPlanId,
    /// Its first revision.
    pub revision: RevisionId,
    /// When it is held.
    pub schedule: Schedule,
    /// Its Choir.
    pub choir: Option<ChoirId>,
    /// Who presides.
    pub presider: NewText,
    /// Where it is held.
    pub location: NewText,
}

impl NewPlan {
    pub(super) fn check_texts(&self) -> Result<(), MassPlanError> {
        for (field, text) in [
            (PlanField::Presider, &self.presider),
            (PlanField::Location, &self.location),
        ] {
            if let NewText::Set(text) = text {
                check_texts(&[(field, text)])?;
            }
        }
        Ok(())
    }

    /// Gives `details` what the caller chose over what the way of creation
    /// put there.
    pub(super) fn apply(&self, details: &mut PlanDetails) {
        details.choir = self.choir;
        if let NewText::Set(presider) = &self.presider {
            details.presider.clone_from(presider);
        }
        if let NewText::Set(location) = &self.location {
            details.location.clone_from(location);
        }
    }
}

/// One Mass plan. Changes go through
/// [`MassPlans`](crate::mass_planning::MassPlans).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassPlan {
    pub(super) id: MassPlanId,
    pub(super) revision: RevisionId,
    pub(super) celebration: CelebrationId,
    pub(super) schedule: Schedule,
    pub(super) language: &'static str,
    pub(super) details: PlanDetails,
    pub(super) template: Option<TemplateProvenance>,
    pub(super) title_cue: TitleCue,
    pub(super) sections: MassSections<PlanItem>,
    /// Exactly the entries its items follow.
    pub(super) bindings: EntryRevisions,
    /// Its own state, not part of a revision.
    pub(super) archive: ArchiveState,
}

impl MassPlan {
    /// Stable identity.
    pub fn id(&self) -> MassPlanId {
        self.id
    }

    /// Identifies the saved state.
    pub fn revision(&self) -> RevisionId {
        self.revision
    }

    /// Whether it was archived on its own. A plan of an archived Celebration
    /// is out of use whatever this says.
    pub fn archive_state(&self) -> ArchiveState {
        self.archive
    }

    /// The Celebration it belongs to.
    pub fn celebration(&self) -> CelebrationId {
        self.celebration
    }

    /// When it is held.
    pub fn schedule(&self) -> Schedule {
        self.schedule
    }

    /// The primary language's display name.
    pub fn language(&self) -> &'static str {
        self.language
    }

    /// Choir, Presider, location, notes, Theme and default headers.
    pub fn details(&self) -> &PlanDetails {
        &self.details
    }

    /// The template it was made from.
    pub fn template(&self) -> Option<TemplateProvenance> {
        self.template
    }

    /// The Celebration-title Cue.
    pub fn title_cue(&self) -> &TitleCue {
        &self.title_cue
    }

    /// The sections and items.
    pub fn sections(&self) -> &MassSections<PlanItem> {
        &self.sections
    }

    /// The header an item projects, if any.
    ///
    /// `shown` is a content header setting and the entry revision it was read
    /// from. An item that follows its entry needs that of the bound revision.
    /// A changed item uses its own copy, and an item with no entry needs none.
    ///
    /// The item's choice comes first, then the content's, then the plan's.
    pub fn header_for<'a>(
        &'a self,
        item: MassItemId,
        shown: Option<(RevisionId, &'a HeaderChoice)>,
    ) -> Result<Option<&'a str>, MassPlanError> {
        let found = self
            .sections
            .item(item)
            .ok_or(MassPlanError::UnknownItem(item))?;
        if let Some(entry) = found.follows()
            && shown.map(|(revision, _)| revision) != self.bindings.get(&entry).copied()
        {
            return Err(MassPlanError::StaleContent(item));
        }
        let content = match found.local() {
            Some(LocalCopy {
                content: LocalContent::Response(content),
                ..
            }) => &content.header,
            _ => shown.map_or(&HeaderChoice::Inherit, |(_, header)| header),
        };
        let choice = match (found.header(), found.item().kind()) {
            (HeaderChoice::Inherit, TemplateItemKind::ResponsePrayer { .. }) => content,
            (own, _) => own,
        };
        Ok(match (choice, found.item().kind()) {
            (HeaderChoice::Own(text), _) => Some(text),
            (HeaderChoice::Inherit, TemplateItemKind::ResponsePrayer { .. }) => {
                self.details.response_header.as_deref()
            }
            (
                HeaderChoice::Inherit,
                TemplateItemKind::ReadingSlot {
                    role: ReadingRole::ResponsorialPsalm,
                },
            ) => self.details.psalm_header.as_deref(),
            _ => None,
        })
    }

    /// The Reading items marked for review, in order: the list an operator
    /// confirms before clearing them all.
    pub fn readings_needing_review(&self) -> Vec<MassItemId> {
        self.items()
            .filter(|item| item.is_reading() && item.needs_review())
            .map(PlanItem::id)
            .collect()
    }

    /// Every item, in order.
    pub(super) fn items(&self) -> impl Iterator<Item = &PlanItem> {
        self.sections
            .sections()
            .iter()
            .flat_map(|section| section.items())
    }
}
