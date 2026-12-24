//! The content of a Mass item, one variant for each kind.

use crate::identity::{GeneralPresentationId, MassItemId, ResponseEntryId, RevisionId};
use crate::mass_planning::items::{
    ChosenSong, PsalmContent, ReadingContent, SequenceCue, SongContent,
};
use crate::mass_planning::plans::{Gap, MassPlanError, PlanField};
use crate::mass_planning::templates::{ReadingRole, TemplateItemKind};
use crate::private_text::PrivateText;
use crate::projected_header::HeaderChoice;
use crate::reusable_content::{PresentationContent, ResponseContent, ResponseFinding};

/// Where a response or General Presentation takes its content from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EntrySource<E, C> {
    /// Nothing chosen yet.
    Unset,
    /// A Library entry, at the revision the plan binds.
    Linked(E),
    /// A Library entry, changed for this Mass.
    Changed {
        /// The entry.
        entry: E,
        /// The entry revision the copy was made from.
        base: RevisionId,
        /// Valid under the entry's rules.
        content: C,
    },
    /// Content for this Mass only, valid under the rules of an entry.
    Own(C),
}

impl<E: Copy, C> EntrySource<E, C> {
    /// The Library entry it names.
    pub fn entry(&self) -> Option<E> {
        match self {
            Self::Linked(entry) | Self::Changed { entry, .. } => Some(*entry),
            Self::Unset | Self::Own(_) => None,
        }
    }

    /// The content it holds itself.
    pub fn content(&self) -> Option<&C> {
        match self {
            Self::Changed { content, .. } | Self::Own(content) => Some(content),
            Self::Unset | Self::Linked(_) => None,
        }
    }

    /// The same entry with another copy, or none. `None` without an entry.
    pub(super) fn with_copy(&self, copy: Option<(RevisionId, C)>) -> Option<Self> {
        let entry = self.entry()?;
        Some(match copy {
            Some((base, content)) => Self::Changed {
                entry,
                base,
                content,
            },
            None => Self::Linked(entry),
        })
    }

    fn checked<X>(self, check: impl FnOnce(C) -> Result<C, X>) -> Result<Self, X> {
        Ok(match self {
            Self::Changed {
                entry,
                base,
                content,
            } => Self::Changed {
                entry,
                base,
                content: check(content)?,
            },
            Self::Own(content) => Self::Own(check(content)?),
            source => source,
        })
    }
}

/// What a Mass item holds. An item never changes its kind.
///
/// Content that is not complete is valid; it is a finding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ItemContent {
    /// A Song.
    Song(SongContent),
    /// A reading other than the Responsorial Psalm.
    Reading {
        /// Which reading, when it comes from a Reading slot.
        role: Option<ReadingRole>,
        /// What it holds.
        reading: ReadingContent,
    },
    /// The Responsorial Psalm.
    Psalm {
        /// The projected header.
        header: HeaderChoice,
        /// What it holds.
        psalm: PsalmContent,
    },
    /// A response or prayer.
    Response {
        /// The projected header, chosen before the content's own.
        header: HeaderChoice,
        /// Where its content is.
        source: EntrySource<ResponseEntryId, ResponseContent>,
    },
    /// A General Presentation.
    GeneralPresentation {
        /// How to deliver it. It stays whatever the source is.
        context: Option<PrivateText>,
        /// Where its content is.
        source: EntrySource<GeneralPresentationId, PresentationContent>,
    },
    /// A checkpoint for the operator. The item's title is its private label.
    Hold,
    /// Program goes black. The item's title is its private label.
    Blackout,
    /// Cues in the order they are presented.
    CustomSequence(Vec<SequenceCue>),
}

impl From<&TemplateItemKind> for ItemContent {
    /// The content a new plan starts with.
    fn from(kind: &TemplateItemKind) -> Self {
        match kind {
            TemplateItemKind::SongSlot { moment } => Self::Song(SongContent {
                moment: Some(moment.clone()),
                ..SongContent::default()
            }),
            TemplateItemKind::Song { arrangement } => Self::Song(SongContent {
                song: Some(ChosenSong {
                    arrangement: *arrangement,
                    copy: None,
                }),
                ..SongContent::default()
            }),
            TemplateItemKind::ReadingSlot {
                role: ReadingRole::ResponsorialPsalm,
                ..
            } => Self::Psalm {
                header: HeaderChoice::Inherit,
                psalm: PsalmContent::default(),
            },
            TemplateItemKind::ReadingSlot { role, exchanges } => Self::Reading {
                role: Some(*role),
                reading: ReadingContent {
                    exchanges: exchanges.clone(),
                    ..ReadingContent::default()
                },
            },
            TemplateItemKind::ResponsePrayer { entry } => Self::Response {
                header: HeaderChoice::Inherit,
                source: EntrySource::Linked(*entry),
            },
            TemplateItemKind::GeneralPresentation { entry } => Self::GeneralPresentation {
                context: None,
                source: EntrySource::Linked(*entry),
            },
            TemplateItemKind::Hold => Self::Hold,
        }
    }
}

impl ItemContent {
    /// Whether nothing was chosen or written for it yet. A Hold or Blackout has
    /// nothing to fill in.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Song(content) => content.song.is_none(),
            Self::Reading { reading, .. } => reading.is_empty(),
            Self::Psalm { psalm, .. } => psalm.is_empty(),
            Self::Response { source, .. } => matches!(source, EntrySource::Unset),
            Self::GeneralPresentation { source, .. } => matches!(source, EntrySource::Unset),
            Self::Hold | Self::Blackout => false,
            Self::CustomSequence(cues) => cues.is_empty(),
        }
    }

    /// What is still missing from content that was started, in the order it is
    /// presented.
    pub(in crate::mass_planning) fn gaps(&self) -> Vec<Gap> {
        match self {
            Self::Song(content) => content
                .copy()
                .filter(|copy| copy.lyrics.sequence.is_empty())
                .map(|_| Gap::EmptySongCopy)
                .into_iter()
                .collect(),
            Self::Reading { reading, .. } => {
                let no_passage = reading.projected && reading.text.is_none();
                let blank = reading
                    .exchanges
                    .iter()
                    .filter(|exchange| exchange.response.text.trim().is_empty())
                    .map(|exchange| Gap::Response(ResponseFinding::BlankResponse(exchange.id)));
                no_passage
                    .then_some(Gap::NoPassage)
                    .into_iter()
                    .chain(blank)
                    .collect()
            }
            Self::Psalm { psalm, .. } => {
                let no_refrain = !psalm.is_empty() && psalm.refrain.is_none();
                let blank = psalm
                    .verses
                    .iter()
                    .enumerate()
                    .filter(|(_, verse)| verse.is_blank())
                    .map(|(index, _)| Gap::BlankVerse(index));
                no_refrain
                    .then_some(Gap::NoRefrain)
                    .into_iter()
                    .chain(blank)
                    .collect()
            }
            Self::Response { source, .. } => {
                let found = source.content().map(ResponseContent::findings);
                found.into_iter().flatten().map(Gap::Response).collect()
            }
            Self::GeneralPresentation { source, .. } => {
                let found = source.content().map(PresentationContent::findings);
                found.into_iter().flatten().map(Gap::Presentation).collect()
            }
            Self::Hold | Self::Blackout => Vec::new(),
            Self::CustomSequence(cues) => cues
                .iter()
                .enumerate()
                .filter(|(_, cue)| cue.is_blank())
                .map(|(index, _)| Gap::BlankCue(index))
                .collect(),
        }
    }

    /// Whether it is part of every Mass, or of those its rule names, rather
    /// than something a Mass requires or not.
    pub(super) fn is_fixed(&self) -> bool {
        matches!(
            self,
            Self::Response { .. } | Self::Hold | Self::Blackout | Self::CustomSequence(_)
        )
    }

    /// Whether `other` is content of the same kind.
    pub(in crate::mass_planning) fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// The content as item `id` keeps it, without blank optional texts.
    pub(super) fn checked(self, id: MassItemId) -> Result<Self, MassPlanError> {
        Ok(match self {
            Self::Song(content) => Self::Song(content.checked()?),
            Self::Reading {
                role: Some(ReadingRole::ResponsorialPsalm),
                ..
            } => return Err(MassPlanError::ContentNotAllowed(id)),
            Self::Reading { role, reading } => Self::Reading {
                role,
                reading: reading.checked().map_err(MassPlanError::Content)?,
            },
            Self::Psalm { header, psalm } => Self::Psalm {
                header: checked_header(header)?,
                psalm: psalm.checked(),
            },
            Self::Response { header, source } => Self::Response {
                header: checked_header(header)?,
                source: source
                    .checked(ResponseContent::checked)
                    .map_err(MassPlanError::Content)?,
            },
            Self::GeneralPresentation { context, source } => Self::GeneralPresentation {
                context: context.filter(|text| !text.is_blank()),
                source: source
                    .checked(PresentationContent::checked)
                    .map_err(MassPlanError::Content)?,
            },
            Self::Hold => Self::Hold,
            Self::Blackout => Self::Blackout,
            Self::CustomSequence(cues) => Self::CustomSequence(
                cues.into_iter()
                    .map(|cue| cue.checked(id))
                    .collect::<Result<_, _>>()?,
            ),
        })
    }
}

/// An own header may not be blank.
pub(super) fn checked_header(header: HeaderChoice) -> Result<HeaderChoice, MassPlanError> {
    if matches!(&header, HeaderChoice::Own(text) if text.trim().is_empty()) {
        return Err(MassPlanError::BlankField(PlanField::HeaderText));
    }
    Ok(header)
}
