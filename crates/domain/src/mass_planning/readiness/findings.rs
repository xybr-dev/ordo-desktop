//! What readiness says: the findings with their causes, what is still unknown,
//! and the state they give.

use crate::identity::{ManagedAssetId, MassItemId, ThemeId};
use crate::mass_planning::cue_flattening::{CuePlace, UnavailableReason};
use crate::mass_planning::plans::{Gap, ScheduleError};
use crate::mass_planning::readiness::LibrarySource;
use crate::mass_planning::templates::Evaluation;
use crate::themes::{ContrastLevel, DegradedCause};

/// The assessment of a plan. It is never the operator's to set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessState {
    /// Something that is meant to be shown cannot be.
    Incomplete,
    /// Everything can be shown, and something should be looked at.
    ReadyWithWarnings,
    /// Nothing needs attention.
    Ready,
}

/// How much a finding matters.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ReadinessGroup {
    /// Something that is meant to be shown cannot be.
    Incomplete,
    /// A warning. The plan can be presented as it is.
    Review,
}

/// Whose finding it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessOwner {
    /// The plan as a whole, its title Cue included.
    Plan,
    /// One item.
    Item(MassItemId),
}

/// What is wrong with a Theme. All of these are warnings, because something
/// complete is drawn whatever happens (Decision 224).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeProblem {
    /// It is archived. It is still shown.
    Archived,
    /// The Parish does not have it.
    Missing,
    /// It is stored but damaged.
    Unreadable,
    /// Its picture cannot be used, so its fallback color is shown.
    Picture(DegradedCause),
    /// Its text is hard to read on its background.
    LowContrast(ContrastLevel),
}

/// Why there is a finding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessCause {
    /// No item gives a Cue.
    EmptyPlan,
    /// The content cannot be shown. An item nobody filled, a Song slot
    /// included, is [`UnavailableReason::NothingChosen`].
    Unavailable(UnavailableReason),
    /// No Slide can be made of the content.
    CannotDraw,
    /// The picture of an image Slide cannot be used.
    PictureUnusable {
        /// The picture.
        image: ManagedAssetId,
        /// Why.
        cause: DegradedCause,
    },
    /// The schedule does not fit the Celebration's date.
    ScheduleMismatch(ScheduleError),
    /// The plan was made without a template and is still empty, and its language
    /// has none that fits the Celebration and no fallback.
    NoTemplate,
    /// A rule now gives this result, which is not the one the plan holds. The
    /// operator made no choice that stands whatever the rule says.
    RuleChanged(Evaluation),
    /// The item has a review mark.
    NeedsReview,
    /// Something is not written yet, but no Cue is unavailable for it: the
    /// congregation would not see it, or whether the item takes part is not
    /// known.
    Unfinished(Gap),
    /// An optional Reading has an acclamation or exchanges of its own but names
    /// no passage, so none of it is shown.
    WrittenButNotShown,
    /// The Library source is archived. It is still shown (Decision 150).
    ArchivedSource(LibrarySource),
    /// Something does not fit on its Slide.
    DoesNotFit,
    /// A character on a Slide has no glyph in any bundled font.
    MissingCharacters,
    /// The title Cue's own picture cannot be used, so its fallback color is
    /// shown.
    TitlePicture(DegradedCause),
    /// The title Cue is hard to read on its own background.
    TitleContrast(ContrastLevel),
    /// Of a Theme the plan shows.
    Theme {
        /// The Theme.
        theme: ThemeId,
        /// What is wrong with it.
        problem: ThemeProblem,
    },
}

impl ReadinessCause {
    /// How much it matters.
    pub fn group(&self) -> ReadinessGroup {
        match self {
            Self::EmptyPlan
            | Self::Unavailable(_)
            | Self::CannotDraw
            | Self::PictureUnusable { .. } => ReadinessGroup::Incomplete,
            Self::ScheduleMismatch(_)
            | Self::NoTemplate
            | Self::RuleChanged(_)
            | Self::NeedsReview
            | Self::Unfinished(_)
            | Self::WrittenButNotShown
            | Self::ArchivedSource(_)
            | Self::DoesNotFit
            | Self::MissingCharacters
            | Self::TitlePicture(_)
            | Self::TitleContrast(_)
            | Self::Theme { .. } => ReadinessGroup::Review,
        }
    }
}

/// One thing to look at.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadinessFinding {
    /// Whose it is.
    pub owner: ReadinessOwner,
    /// Where to look first. `None` is the plan as a whole, as for a Theme that
    /// it owns. An item that gives no
    /// Cue there still has the place.
    pub place: Option<CuePlace>,
    /// Why.
    pub cause: ReadinessCause,
    /// How often it occurs: the parts of the item it affects, or for a Theme
    /// the items that show it, the title Cue among them. At least 1.
    pub count: usize,
}

/// Something that has to be checked before the plan can be called ready.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unchecked {
    /// Whether the Cue at this place can be drawn and fits.
    Slide(CuePlace),
    /// Whether this picture can be used.
    Picture(ManagedAssetId),
    /// The picture and contrast of this Theme.
    Theme(ThemeId),
    /// How the title Cue reads on its own background.
    TitleContrast,
}

/// How many findings a plan has in each group.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReadinessCounts {
    /// Incomplete presentation.
    pub incomplete: usize,
    /// Review recommended.
    pub review: usize,
}

/// What is known of a plan's readiness. It has no default, which would read as
/// ready.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Readiness {
    /// Incomplete ones first; in each group those of the plan, then those of
    /// the items in outline order.
    pub findings: Vec<ReadinessFinding>,
    /// What is still unknown, each once.
    pub unchecked: Vec<Unchecked>,
}

impl Readiness {
    /// The assessment, or `None` while something unknown could still make the
    /// plan incomplete or give a warning. A plan known to be incomplete is so
    /// whatever else is found.
    pub fn state(&self) -> Option<ReadinessState> {
        let counts = self.counts();
        if counts.incomplete > 0 {
            Some(ReadinessState::Incomplete)
        } else if !self.unchecked.is_empty() {
            None
        } else if counts.review > 0 {
            Some(ReadinessState::ReadyWithWarnings)
        } else {
            Some(ReadinessState::Ready)
        }
    }

    /// How many findings each group has so far.
    pub fn counts(&self) -> ReadinessCounts {
        let incomplete = self
            .findings
            .iter()
            .filter(|finding| finding.cause.group() == ReadinessGroup::Incomplete)
            .count();
        ReadinessCounts {
            incomplete,
            review: self.findings.len() - incomplete,
        }
    }
}
