//! The template and its items.

use std::collections::BTreeSet;
use std::fmt;

use crate::identity::{
    ArrangementId, GeneralPresentationId, MassItemId, MassTemplateId, ResponseEntryId, RevisionId,
};
use crate::mass_planning::items::ReadingExchanges;
use crate::mass_planning::templates::rules::{ConditionalRule, LiturgicalDay, Season};
use crate::mass_sections::{MassItem, MassSections};
use crate::reusable_content::ReusableContentError;

/// Whether a Mass needs an item.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Requirement {
    /// Each Mass plan must fill it.
    Required,
    /// It may be left empty.
    Optional,
    /// It is always part of the Mass.
    Always,
    /// A rule decides for each Celebration.
    Conditional(ConditionalRule),
}

impl Requirement {
    /// Whether an item may have it. `fixed` items, such as Responses and Holds,
    /// are always or conditionally present; everything else is required,
    /// optional or conditional (Decision 287).
    pub(in crate::mass_planning) fn allowed(&self, fixed: bool) -> bool {
        match self {
            Self::Conditional(_) => true,
            Self::Always => fixed,
            Self::Required | Self::Optional => !fixed,
        }
    }
}

/// The part of the readings a Reading slot stands for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadingRole {
    /// First Reading.
    FirstReading,
    /// Responsorial Psalm.
    ResponsorialPsalm,
    /// Second Reading.
    SecondReading,
    /// Gospel Acclamation.
    GospelAcclamation,
    /// Gospel.
    Gospel,
}

/// What a template item holds. A slot holds no more than the exchanges every
/// plan says around its reading; the others link to the Library.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TemplateItemKind {
    /// A Song each plan chooses.
    SongSlot {
        /// The usual liturgical moment, in the Song Library's words.
        moment: String,
    },
    /// A reading each plan fills.
    ReadingSlot {
        /// Which reading.
        role: ReadingRole,
        /// What a new plan says around it. The Responsorial Psalm has none.
        exchanges: ReadingExchanges,
    },
    /// A fixed Song.
    Song {
        /// The linked Arrangement.
        arrangement: ArrangementId,
    },
    /// A recurring response or prayer.
    ResponsePrayer {
        /// The linked Library entry.
        entry: ResponseEntryId,
    },
    /// A recurring General Presentation.
    GeneralPresentation {
        /// The linked Library entry.
        entry: GeneralPresentationId,
    },
    /// A pause.
    Hold,
}

/// One valid item of a template.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TemplateItem {
    id: MassItemId,
    title: String,
    requirement: Requirement,
    kind: TemplateItemKind,
}

impl TemplateItem {
    /// An item with a title, a requirement its kind allows and, for a Song
    /// slot, a moment. The exchanges of a Reading slot follow the rules of a
    /// Library entry's.
    pub fn new(
        id: MassItemId,
        title: &str,
        requirement: Requirement,
        kind: TemplateItemKind,
    ) -> Result<Self, TemplateItemError> {
        if title.trim().is_empty() {
            return Err(TemplateItemError::BlankTitle);
        }
        if matches!(&kind, TemplateItemKind::SongSlot { moment } if moment.trim().is_empty()) {
            return Err(TemplateItemError::BlankMoment);
        }
        if let TemplateItemKind::ReadingSlot { role, exchanges } = &kind {
            if *role == ReadingRole::ResponsorialPsalm && !exchanges.is_empty() {
                return Err(TemplateItemError::PsalmExchanges);
            }
            exchanges.check().map_err(TemplateItemError::Exchanges)?;
        }
        let fixed = matches!(
            kind,
            TemplateItemKind::ResponsePrayer { .. } | TemplateItemKind::Hold
        );
        if !requirement.allowed(fixed) {
            return Err(TemplateItemError::RequirementNotAllowed);
        }
        Ok(Self {
            id,
            title: title.to_owned(),
            requirement,
            kind,
        })
    }

    /// Stable identity.
    pub fn id(&self) -> MassItemId {
        self.id
    }

    /// The title, as authored.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Whether a Mass needs it.
    pub fn requirement(&self) -> &Requirement {
        &self.requirement
    }

    /// What it holds.
    pub fn kind(&self) -> &TemplateItemKind {
        &self.kind
    }

    /// The same content under another identity.
    pub(in crate::mass_planning) fn with_id(&self, id: MassItemId) -> Self {
        Self { id, ..self.clone() }
    }
}

impl MassItem for TemplateItem {
    fn id(&self) -> MassItemId {
        self.id
    }
}

/// Why a template item is refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TemplateItemError {
    /// The title is blank.
    BlankTitle,
    /// A Song slot's moment is blank.
    BlankMoment,
    /// This kind of item cannot have this requirement.
    RequirementNotAllowed,
    /// The Responsorial Psalm has no exchanges.
    PsalmExchanges,
    /// The exchanges of a Reading slot break the rules of a Library entry's.
    Exchanges(ReusableContentError),
}

impl fmt::Display for TemplateItemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BlankTitle => "the item title is blank",
            Self::BlankMoment => "the Song slot moment is blank",
            Self::RequirementNotAllowed => "this kind of item cannot have that requirement",
            Self::PsalmExchanges => "the Responsorial Psalm has no exchanges",
            Self::Exchanges(cause) => return cause.fmt(f),
        })
    }
}

impl std::error::Error for TemplateItemError {}

/// The editable description of a template besides its name and sections.
///
/// Days and seasons are advice for ranking only. Text that is present is not
/// blank.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TemplateDetails {
    /// What the template is for.
    pub purpose: Option<String>,
    /// The days it is recommended for.
    pub days: BTreeSet<LiturgicalDay>,
    /// The seasons it is recommended for.
    pub seasons: BTreeSet<Season>,
    /// Default projected Response header, in the template's language.
    pub response_header: Option<String>,
    /// Default projected Responsorial Psalm header, in the template's language.
    pub psalm_header: Option<String>,
}

/// What the caller supplies to create a template.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassTemplateDraft {
    /// Unique among templates, ignoring case and spacing.
    pub name: String,
    /// A language from Ordo's list, fixed from now on.
    pub language: String,
    /// The description.
    pub details: TemplateDetails,
    /// The starting structure.
    pub sections: MassSections<TemplateItem>,
}

impl MassTemplateDraft {
    /// A draft with no optional description.
    pub fn new(
        name: impl Into<String>,
        language: impl Into<String>,
        sections: MassSections<TemplateItem>,
    ) -> Self {
        Self {
            name: name.into(),
            language: language.into(),
            details: TemplateDetails::default(),
            sections,
        }
    }
}

/// One Mass template. Changes go through
/// [`MassTemplates`](crate::mass_planning::MassTemplates), which keeps the
/// rules that span templates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MassTemplate {
    pub(in crate::mass_planning) id: MassTemplateId,
    pub(in crate::mass_planning) name: String,
    pub(in crate::mass_planning) language: &'static str,
    pub(in crate::mass_planning) details: TemplateDetails,
    pub(in crate::mass_planning) sections: MassSections<TemplateItem>,
    pub(in crate::mass_planning) revision: RevisionId,
    pub(in crate::mass_planning) fallback: bool,
    pub(in crate::mass_planning) archived: bool,
}

impl MassTemplate {
    /// Stable identity.
    pub fn id(&self) -> MassTemplateId {
        self.id
    }

    /// The name, as authored.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The language's display name.
    pub fn language(&self) -> &'static str {
        self.language
    }

    /// Purpose, applicability and default headers.
    pub fn details(&self) -> &TemplateDetails {
        &self.details
    }

    /// The sections and items.
    pub fn sections(&self) -> &MassSections<TemplateItem> {
        &self.sections
    }

    /// Identifies the saved state of the content.
    pub fn revision(&self) -> RevisionId {
        self.revision
    }

    /// Whether this is its language's fallback.
    pub fn is_fallback(&self) -> bool {
        self.fallback
    }

    /// Whether it is archived, which makes it read-only.
    pub fn is_archived(&self) -> bool {
        self.archived
    }
}
