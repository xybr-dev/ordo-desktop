//! What the lists and a Mass's page say of readiness, as far as it is known.

use domain::mass_planning::ReadinessState;
use gpui::{Div, ParentElement as _, Styled as _, div, prelude::*, rgb};
use ui::{
    environment::UiEnvironment,
    primitives::record::{Marker, Status, StatusTone},
    tokens,
};

use crate::masses::readiness::Answer;

/// One plan's readiness in words. A plan not worked out is never ready.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Standing {
    /// Not worked out, or only in part; `review` counts the warnings so far.
    Checking {
        review: usize,
    },
    Ready,
    Warnings {
        review: usize,
    },
    Incomplete {
        incomplete: usize,
        review: usize,
    },
    /// The stored records do not let it be worked out.
    Unreadable,
}

pub(super) fn warnings(count: usize) -> String {
    match count {
        1 => "1 warning".to_owned(),
        n => format!("{n} warnings"),
    }
}

impl Standing {
    /// What `answer` says. `gave_up` is that no more will be learnt, so what
    /// is unknown is not said to be on its way.
    pub(crate) fn of(answer: Option<&Answer>, gave_up: bool) -> Self {
        match Self::known(answer) {
            Self::Checking { .. } if gave_up => Self::Unreadable,
            known => known,
        }
    }

    fn known(answer: Option<&Answer>) -> Self {
        let (state, counts) = match answer {
            None => return Self::Checking { review: 0 },
            Some(Answer::Unreadable) => return Self::Unreadable,
            Some(Answer::Known { state, counts, .. }) => (*state, *counts),
        };
        match state {
            None => Self::Checking {
                review: counts.review,
            },
            Some(ReadinessState::Ready) => Self::Ready,
            Some(ReadinessState::ReadyWithWarnings) => Self::Warnings {
                review: counts.review,
            },
            Some(ReadinessState::Incomplete) => Self::Incomplete {
                incomplete: counts.incomplete,
                review: counts.review,
            },
        }
    }

    pub(crate) fn words(self) -> String {
        match self {
            Self::Checking { review: 0 } => "Checking readiness".to_owned(),
            Self::Checking { review } => {
                format!("Checking readiness \u{b7} {}", warnings(review))
            }
            Self::Ready => "Ready".to_owned(),
            Self::Warnings { review } => format!("Ready with warnings ({review})"),
            Self::Incomplete {
                incomplete,
                review: 0,
            } => format!("Incomplete ({incomplete})"),
            Self::Incomplete { incomplete, review } => {
                format!("Incomplete ({incomplete}) \u{b7} {}", warnings(review))
            }
            Self::Unreadable => "Can\u{2019}t be checked".to_owned(),
        }
    }

    /// The tone of its marker; none while it is still being checked.
    pub(crate) fn tone(self) -> Option<StatusTone> {
        match self {
            Self::Checking { .. } => None,
            Self::Ready => Some(StatusTone::Live),
            Self::Warnings { .. } => Some(StatusTone::Warning),
            Self::Incomplete { .. } | Self::Unreadable => Some(StatusTone::Danger),
        }
    }

    /// Whether the plan passes the Readiness filter. One still being checked
    /// passes either choice, so that it is never hidden for being unknown.
    pub(crate) fn passes(self, ready: bool) -> bool {
        match self {
            Self::Checking { .. } => true,
            Self::Ready => ready,
            Self::Warnings { .. } | Self::Incomplete { .. } | Self::Unreadable => !ready,
        }
    }
}

/// A marker and words for a toned state, and muted words for the rest.
pub(super) fn label(text: String, tone: Option<StatusTone>, environment: UiEnvironment) -> Div {
    let Some(tone) = tone else {
        let palette = tokens::palette(environment.appearance());
        return div().text_color(rgb(palette.text_muted)).child(text);
    };
    let marker = match tone {
        StatusTone::Danger => Marker::Diamond,
        StatusTone::Warning => Marker::Square,
        StatusTone::Live => Marker::Dot,
    };
    div().child(Status::new(text, tone, marker, environment))
}

/// The label of one plan, under a selector that names what it says.
pub(super) fn plan_label(standing: Standing, environment: UiEnvironment) -> Div {
    let words = standing.words();
    let selector = format!("readiness-{words}");
    label(words, standing.tone(), environment).debug_selector(move || selector)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_will_never_be_known_is_not_said_to_be_on_its_way() {
        assert_eq!(Standing::of(None, false).words(), "Checking readiness");
        assert_eq!(Standing::of(None, true).words(), "Can\u{2019}t be checked");
    }
}
