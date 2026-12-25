//! What readiness is worked out from: the Library, the Themes, and what only a
//! renderer or the disk can know.

use std::collections::{BTreeMap, BTreeSet};

use crate::identity::{ArrangementId, ManagedAssetId, ThemeId};
use crate::mass_planning::cue_flattening::{LibraryContent, PlanCue};
use crate::mass_planning::interface::MassTemplates;
use crate::mass_planning::plans::LinkedEntry;
use crate::mass_planning::theme_resolution::ThemeState;
use crate::themes::{Background, ContrastLevel, DegradedCause};

/// What drawing one Cue showed, every piece of a divided text included.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlideCheck {
    /// It was drawn. Both can be wrong at once.
    Drawn {
        /// Everything fits.
        fits: bool,
        /// Some character has no glyph in any bundled font.
        missing_characters: bool,
    },
    /// No Slide can be made of it.
    CannotDraw,
}

/// What reading one picture showed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PictureCheck {
    /// It can be drawn.
    Usable,
    /// It cannot.
    Unusable(DegradedCause),
}

/// What looking at one Theme showed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThemeCheck {
    /// Its background picture. A Theme without one is usable.
    pub picture: PictureCheck,
    /// How text reads on its background: the worst over the plan's Slides that
    /// show it, not that of a specimen. A title Cue with a background of its own
    /// is not one of them.
    pub contrast: ContrastLevel,
}

/// What was checked so far for one plan. `None` is unknown, which is never the
/// same as good.
///
/// An answer is about exactly what is asked: the content of the Cue, not its
/// place, and the Theme as it is now. A caller that keeps answers finds them by
/// that content, so that what was edited since is unknown.
pub trait ReadinessChecks {
    /// What drawing this Cue with this Theme showed. The Cue is one of
    /// [`MassPlans::cues`](crate::mass_planning::MassPlans::cues), before its text is divided into pieces.
    fn slide(&self, cue: &PlanCue, theme: ThemeId) -> Option<SlideCheck>;

    /// Whether the picture of an image Slide or of the title Cue can be used.
    fn picture(&self, image: ManagedAssetId) -> Option<PictureCheck>;

    /// What looking at this Theme showed.
    fn theme(&self, theme: ThemeId) -> Option<ThemeCheck>;

    /// How the title Cue reads in this Theme's colors on a background of its
    /// own.
    fn title_contrast(
        &self,
        title: &PlanCue,
        theme: ThemeId,
        background: &Background,
    ) -> Option<ContrastLevel>;
}

/// A Library source a Mass item names.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LibrarySource {
    /// An Arrangement.
    Arrangement(ArrangementId),
    /// A response, prayer or General Presentation.
    Entry(LinkedEntry),
}

/// What the Parish has besides its plans.
#[derive(Clone, Copy)]
pub struct ReadinessSources<'a> {
    /// The Library content the plan uses.
    pub library: &'a LibraryContent<'a>,
    /// What is archived. An Arrangement counts as archived with its Song.
    pub archived: &'a BTreeSet<LibrarySource>,
    /// The Mass templates.
    pub templates: &'a MassTemplates,
    /// The Theme of a plan without a Mass Theme.
    pub parish_default: ThemeId,
    /// The Themes the Parish has. What is not listed is missing, except the
    /// built-in one.
    pub themes: &'a BTreeMap<ThemeId, ThemeState>,
    /// What was measured and read so far.
    pub checks: &'a dyn ReadinessChecks,
}
