//! The Cues of a Custom sequence.

use crate::identity::{MassItemId, SequenceCueId};
use crate::mass_planning::plans::MassPlanError;
use crate::private_text::PrivateText;
use crate::projected_header::HeaderChoice;
use crate::reusable_content::{Prompt, Response, SlideContent, first_repeat};

/// One Cue of a Custom sequence. It keeps its identity when it is edited or
/// moved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SequenceCue {
    /// Stable identity, unique in its sequence.
    pub id: SequenceCueId,
    /// What it does.
    pub content: CueContent,
}

/// What a Cue of a Custom sequence does. Its words may be blank while they are
/// being written; an own header may not.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CueContent {
    /// A response of the congregation.
    Response {
        /// The projected header.
        header: HeaderChoice,
        /// The projected words.
        response: Response,
    },
    /// A text Slide. An image Slide is refused.
    Slide(SlideContent),
    /// Words for the operator only.
    Prompt(Prompt),
    /// The projected Slide stays as it is until the operator continues.
    Wait {
        /// What to wait for.
        label: Option<PrivateText>,
    },
    /// A checkpoint for the operator, with black output.
    Hold {
        /// What it is for.
        label: Option<PrivateText>,
    },
    /// Program goes black until the operator restores it.
    Blackout {
        /// What it is for.
        label: Option<PrivateText>,
    },
}

/// The Cues of item `id` without blank optional texts.
pub(super) fn checked_cues(
    cues: Vec<SequenceCue>,
    id: MassItemId,
) -> Result<Vec<SequenceCue>, MassPlanError> {
    if let Some(cue) = first_repeat(cues.iter().map(|cue| cue.id)) {
        return Err(MassPlanError::DuplicateCue(cue));
    }
    cues.into_iter()
        .map(|cue| {
            Ok(SequenceCue {
                id: cue.id,
                content: cue.content.checked(id)?,
            })
        })
        .collect()
}

impl CueContent {
    /// The Cue of item `id` without blank optional texts.
    fn checked(self, id: MassItemId) -> Result<Self, MassPlanError> {
        let present = |label: Option<PrivateText>| label.filter(|text| !text.is_blank());
        Ok(match self {
            Self::Response { header, response } => Self::Response {
                header: super::content::checked_header(header)?,
                response,
            },
            Self::Slide(SlideContent::Image { .. }) => {
                return Err(MassPlanError::ContentNotAllowed(id));
            }
            Self::Slide(slide) => Self::Slide(slide.without_blanks()),
            Self::Prompt(prompt) => Self::Prompt(prompt),
            Self::Wait { label } => Self::Wait {
                label: present(label),
            },
            Self::Hold { label } => Self::Hold {
                label: present(label),
            },
            Self::Blackout { label } => Self::Blackout {
                label: present(label),
            },
        })
    }

    /// Whether it shows its words to the congregation.
    pub(super) fn is_projected(&self) -> bool {
        matches!(self, Self::Response { .. } | Self::Slide(_))
    }

    /// Whether the words it is there for are still missing.
    pub(super) fn is_blank(&self) -> bool {
        match self {
            Self::Response { response, .. } => response.text.trim().is_empty(),
            Self::Slide(SlideContent::Text { body, .. }) => body.trim().is_empty(),
            Self::Slide(SlideContent::Image { image, .. }) => image.is_none(),
            Self::Prompt(prompt) => prompt.text.is_blank(),
            Self::Wait { .. } | Self::Hold { .. } | Self::Blackout { .. } => false,
        }
    }
}
