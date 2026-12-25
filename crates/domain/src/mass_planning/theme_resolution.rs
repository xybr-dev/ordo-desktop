//! Which Theme a plan's title Cue and items show, and where it comes from
//! (Decisions 20 and 95).

use std::fmt;

use crate::identity::{MassItemId, ThemeId};
use crate::mass_planning::plans::{MassPlan, TitleAppearance};
use crate::themes::ordo_black;

/// What can have a Theme of its own instead of the Mass Theme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeOwner {
    /// The Celebration-title Cue.
    TitleCue,
    /// A Mass item.
    Item(MassItemId),
}

impl fmt::Display for ThemeOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TitleCue => f.write_str("the title Cue"),
            Self::Item(id) => write!(f, "item {id}"),
        }
    }
}

/// Where a shown Theme comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeSource {
    /// The owner's own choice.
    Override,
    /// The plan's Mass Theme.
    MassTheme,
    /// The parish default, because the plan has no Mass Theme.
    ParishDefault,
}

/// What the Parish has of a Theme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeState {
    /// In the Theme library.
    Available,
    /// Archived. Plans that name it still show it (Decision 103).
    Archived,
    /// Stored, but damaged. What is drawn instead is the renderer's choice, as
    /// for a missing one.
    Unreadable,
    /// Not stored.
    Missing,
}

/// The Theme one owner shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShownTheme {
    /// The Theme, also when it is archived or missing.
    pub theme: ThemeId,
    /// Where it comes from.
    pub source: ThemeSource,
    /// What the Parish has of it.
    pub state: ThemeState,
}

/// One override as the operator reviews it before a new Mass Theme is set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OverrideReview {
    /// Whose it is.
    pub owner: ThemeOwner,
    /// What it shows now, and still shows when the override is kept.
    pub now: ShownTheme,
    /// What it would show when the override is removed.
    pub inherited: ShownTheme,
}

impl MassPlan {
    /// What the title Cue and then each item show, in order, every kind of item
    /// included. `state` says what the Parish has of a Theme; it is not asked
    /// about the built-in one, which is always there.
    ///
    /// A title Cue with its own picture still takes its Theme from the plan.
    pub fn shown_themes(
        &self,
        parish_default: ThemeId,
        state: impl Fn(ThemeId) -> ThemeState,
    ) -> Vec<(ThemeOwner, ShownTheme)> {
        let inherited = inherited(self.details().theme, parish_default);
        self.theme_choices()
            .map(|(owner, own)| {
                let (theme, source) = own.map_or(inherited, |own| (own, ThemeSource::Override));
                (owner, shown(theme, source, &state))
            })
            .collect()
    }

    /// Every override, in order, with what its owner would inherit if
    /// `mass_theme` were the Mass Theme. Changes nothing; `state` is as for
    /// [`Self::shown_themes`].
    pub fn review_theme_overrides(
        &self,
        mass_theme: Option<ThemeId>,
        parish_default: ThemeId,
        state: impl Fn(ThemeId) -> ThemeState,
    ) -> Vec<OverrideReview> {
        let (theme, source) = inherited(mass_theme, parish_default);
        let inherited = shown(theme, source, &state);
        self.theme_choices()
            .filter_map(|(owner, own)| {
                Some(OverrideReview {
                    owner,
                    now: shown(own?, ThemeSource::Override, &state),
                    inherited,
                })
            })
            .collect()
    }

    /// The title Cue and each item with its override, if it has one.
    fn theme_choices(&self) -> impl Iterator<Item = (ThemeOwner, Option<ThemeId>)> {
        let title = match self.title_cue().appearance {
            TitleAppearance::Theme(theme) => Some(theme),
            TitleAppearance::Inherit | TitleAppearance::Background(_) => None,
        };
        let items = self
            .sections()
            .sections()
            .iter()
            .flat_map(|section| section.items())
            .map(|item| (ThemeOwner::Item(item.id()), item.theme()));
        std::iter::once((ThemeOwner::TitleCue, title)).chain(items)
    }
}

/// What an owner without an override shows.
fn inherited(mass_theme: Option<ThemeId>, parish_default: ThemeId) -> (ThemeId, ThemeSource) {
    match mass_theme {
        Some(theme) => (theme, ThemeSource::MassTheme),
        None => (parish_default, ThemeSource::ParishDefault),
    }
}

fn shown(theme: ThemeId, source: ThemeSource, state: impl Fn(ThemeId) -> ThemeState) -> ShownTheme {
    let state = if theme == ordo_black().id() {
        ThemeState::Available
    } else {
        state(theme)
    };
    ShownTheme {
        theme,
        source,
        state,
    }
}
