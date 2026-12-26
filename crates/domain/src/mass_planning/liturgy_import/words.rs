//! The parts of a Reading or Psalm, and what a plan and a file say in each.

use crate::identity::{EntityId, ExchangeId, PsalmVerseId};
use crate::mass_planning::{ItemContent, PsalmContent, PsalmVerse, ReadingContent, ReadingRole};
use crate::private_text::PrivateText;
use crate::projected_header::HeaderChoice;
use crate::reusable_content::{Exchange, Prompt, PromptSpeaker, Response, ResponseSpeaker};

use super::review::Reason;
use super::{ImportReading, ImportResponse, Named, ResponsePlace};

/// One part of a Reading or of the Responsorial Psalm.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Part {
    /// What a reading of the file gives: its title, reference and passage, or
    /// the reference and verses of a Psalm.
    Passage,
    /// The refrain of a Psalm.
    Refrain,
    /// The acclamation of a Reading.
    Acclamation,
    /// The exchanges before the passage.
    Opening,
    /// The exchanges after the passage.
    Closing,
}

impl Part {
    /// Every part a response may be.
    pub(super) const OF_RESPONSES: [Self; 4] = [
        Self::Refrain,
        Self::Acclamation,
        Self::Opening,
        Self::Closing,
    ];

    /// Whether several entries may go there.
    pub(super) fn is_list(self) -> bool {
        matches!(self, Self::Opening | Self::Closing)
    }

    /// The parts `content` has.
    pub(super) fn all_of(content: &ItemContent) -> &'static [Self] {
        match content {
            ItemContent::Reading { .. } => &[
                Self::Passage,
                Self::Acclamation,
                Self::Opening,
                Self::Closing,
            ],
            ItemContent::Psalm { .. } => &[Self::Passage, Self::Refrain],
            _ => &[],
        }
    }
}

/// Words of an item marked for review that a file may leave out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReusedWords {
    /// The proclamation title.
    Title,
    /// Where the passage or Psalm is from.
    Reference,
    /// The refrain of a Psalm.
    Refrain,
    /// The acclamation of a Reading.
    Acclamation,
}

impl From<ResponsePlace> for Part {
    fn from(place: ResponsePlace) -> Self {
        match place {
            ResponsePlace::PsalmRefrain => Self::Refrain,
            ResponsePlace::Acclamation => Self::Acclamation,
            ResponsePlace::Opening => Self::Opening,
            ResponsePlace::Closing => Self::Closing,
        }
    }
}

/// One response as a plan would hold it in some part.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Said<'a> {
    prompt: Option<(PromptSpeaker, &'a str)>,
    speaker: ResponseSpeaker,
    pub(super) text: &'a str,
}

impl<'a> Said<'a> {
    /// What `response` says in `part`, without what has no place there. A
    /// speaker that is missing or not known is the editor's default.
    pub(super) fn by(response: &'a ImportResponse, part: Part) -> Self {
        let prompt_speaker = match response.prompt_speaker {
            Some(Named::Known(speaker)) => speaker,
            _ => PromptSpeaker::default(),
        };
        let speaker = match response.speaker {
            Some(Named::Known(speaker)) if part != Part::Refrain => speaker,
            _ => ResponseSpeaker::default(),
        };
        let prompt = response.prompt.as_ref().filter(|_| part.is_list());
        Self {
            prompt: prompt.map(|text| (prompt_speaker, text.for_operator())),
            speaker,
            text: &response.text,
        }
    }

    fn in_exchange(exchange: &'a Exchange) -> Self {
        let prompt = exchange.prompt.as_ref();
        Self {
            prompt: prompt.map(|prompt| (prompt.speaker, prompt.text.for_operator())),
            ..Self::in_response(&exchange.response)
        }
    }

    fn in_response(response: &'a Response) -> Self {
        Self {
            prompt: None,
            speaker: response.speaker,
            text: &response.text,
        }
    }

    fn response(self) -> Response {
        Response {
            speaker: self.speaker,
            text: self.text.to_owned(),
        }
    }

    fn is_blank(&self) -> bool {
        self.prompt.is_none() && self.text.trim().is_empty()
    }
}

/// What `content` says in a part of responses. A blank says nothing.
pub(super) fn said_in(content: &ItemContent, part: Part) -> Vec<Said<'_>> {
    let mut said: Vec<Said<'_>> = match (content, part) {
        (ItemContent::Psalm { psalm, .. }, Part::Refrain) => {
            let refrain = psalm.refrain.iter();
            refrain
                .map(|text| Said {
                    prompt: None,
                    speaker: ResponseSpeaker::default(),
                    text,
                })
                .collect()
        }
        (ItemContent::Reading { reading, .. }, Part::Acclamation) => {
            reading.acclamation.iter().map(Said::in_response).collect()
        }
        (ItemContent::Reading { reading, .. }, Part::Opening) => {
            let opening = reading.exchanges.opening.iter();
            opening.map(Said::in_exchange).collect()
        }
        (ItemContent::Reading { reading, .. }, Part::Closing) => {
            let closing = reading.exchanges.closing.iter();
            closing.map(Said::in_exchange).collect()
        }
        _ => Vec::new(),
    };
    said.retain(|said| !said.is_blank());
    said
}

/// Whether nothing is written in a part.
pub(super) fn is_blank(content: &ItemContent, part: Part) -> bool {
    match (content, part) {
        (ItemContent::Reading { reading, .. }, Part::Passage) => {
            reading.title.is_none() && reading.reference.is_none() && reading.text.is_none()
        }
        (ItemContent::Psalm { psalm, .. }, Part::Passage) => {
            psalm.reference.is_none() && written(psalm).next().is_none()
        }
        _ => said_in(content, part).is_empty(),
    }
}

/// Whether the words in a part are the template's, which nobody wrote for this
/// Mass.
pub(super) fn is_templates(content: &ItemContent, part: Part) -> bool {
    let templates = matches!(
        content,
        ItemContent::Reading {
            own_exchanges: false,
            ..
        }
    );
    templates && part.is_list()
}

fn written(psalm: &PsalmContent) -> impl Iterator<Item = &PrivateText> {
    let verses = psalm.verses.iter().map(|verse| &verse.text);
    verses.filter(|text| !text.is_blank())
}

/// The text of a Reading, or the first verse of a Psalm.
pub(super) fn first_verse(content: &ItemContent) -> Option<&str> {
    let text = match content {
        ItemContent::Reading { reading, .. } => reading.text.as_ref(),
        ItemContent::Psalm { psalm, .. } => written(psalm).next(),
        _ => None,
    };
    text.map(PrivateText::for_operator)
}

/// Whether the plan has the passage of `reading`, and the reference and title
/// the file gives. What the file leaves out is not compared.
pub(super) fn has_passage(content: &ItemContent, reading: &ImportReading) -> bool {
    let given = |file: &Option<String>, plan: &Option<String>| file.is_none() || file == plan;
    match content {
        ItemContent::Reading { reading: held, .. } => {
            held.text.as_ref() == Some(&reading.text)
                && given(&reading.citation, &held.reference)
                && given(&reading.title, &held.title)
        }
        ItemContent::Psalm { psalm, .. } => {
            given(&reading.citation, &psalm.reference) && same_verses(psalm, reading)
        }
        _ => false,
    }
}

fn same_verses(psalm: &PsalmContent, reading: &ImportReading) -> bool {
    // Blank Psalms are common, and the verses of a file cost a pass over it.
    written(psalm).next().is_some() && written(psalm).eq(reading.verses().iter())
}

/// Everything a part says, spelled so that two different parts never look the
/// same. It is only for comparing.
pub(super) fn spelled(content: &ItemContent, part: Part) -> PrivateText {
    let all = match (content, part) {
        (ItemContent::Reading { reading, .. }, Part::Passage) => {
            let text = reading.text.as_ref().map(PrivateText::for_operator);
            format!("{:?}", (&reading.title, &reading.reference, text))
        }
        (ItemContent::Psalm { psalm, .. }, Part::Passage) => {
            let verses: Vec<&str> = written(psalm).map(PrivateText::for_operator).collect();
            format!("{:?}", (&psalm.reference, verses))
        }
        _ => {
            let said = said_in(content, part).into_iter();
            let said: Vec<_> = said
                .map(|said| (said.prompt, said.speaker, said.text))
                .collect();
            format!("{said:?}")
        }
    };
    all.into()
}

/// The content of an item added for a reading of this role.
pub(super) fn empty_item(role: ReadingRole) -> ItemContent {
    match role {
        ReadingRole::ResponsorialPsalm => ItemContent::Psalm {
            header: HeaderChoice::Inherit,
            psalm: PsalmContent::default(),
        },
        role => ItemContent::Reading {
            role: Some(role),
            own_exchanges: false,
            reading: ReadingContent::default(),
        },
    }
}

/// The title and reference `content` has and `reading` does not.
pub(super) fn left_out(content: &ItemContent, reading: &ImportReading) -> Vec<ReusedWords> {
    let (title, reference) = match content {
        ItemContent::Reading { reading, .. } => (&reading.title, &reading.reference),
        ItemContent::Psalm { psalm, .. } => (&None, &psalm.reference),
        _ => (&None, &None),
    };
    let title = title.is_some() && reading.title.is_none();
    let reference = reference.is_some() && reading.citation.is_none();
    let title = title.then_some(ReusedWords::Title);
    let reference = reference.then_some(ReusedWords::Reference);
    title.into_iter().chain(reference).collect()
}

/// Removes words from an item.
pub(super) fn empty(content: &mut ItemContent, words: ReusedWords) {
    match (content, words) {
        (ItemContent::Reading { reading, .. }, ReusedWords::Title) => reading.title = None,
        (ItemContent::Reading { reading, .. }, ReusedWords::Reference) => reading.reference = None,
        (ItemContent::Reading { reading, .. }, ReusedWords::Acclamation) => {
            reading.acclamation = None;
        }
        (ItemContent::Psalm { psalm, .. }, ReusedWords::Reference) => psalm.reference = None,
        (ItemContent::Psalm { psalm, .. }, ReusedWords::Refrain) => psalm.refrain = None,
        _ => {}
    }
}

/// Puts a reading of the file in the passage. The title and reference it leaves
/// out stay.
pub(super) fn put_passage(
    content: &mut ItemContent,
    reading: &ImportReading,
    new_id: &mut impl FnMut() -> EntityId,
) {
    match content {
        ItemContent::Reading { reading: held, .. } => {
            held.text = Some(reading.text.clone());
            replace(&mut held.title, &reading.title);
            replace(&mut held.reference, &reading.citation);
        }
        ItemContent::Psalm { psalm, .. } => {
            if !same_verses(psalm, reading) {
                let verses = reading.verses().into_iter();
                psalm.verses = verses
                    .map(|text| PsalmVerse {
                        id: PsalmVerseId::from_entity(new_id()),
                        text,
                    })
                    .collect();
            }
            replace(&mut psalm.reference, &reading.citation);
        }
        _ => {}
    }
}

fn replace(held: &mut Option<String>, file: &Option<String>) {
    if file.is_some() {
        held.clone_from(file);
    }
}

/// Puts responses of the file in a part, in the place of what it says.
pub(super) fn put_said(
    content: &mut ItemContent,
    part: Part,
    said: &[Said<'_>],
    new_id: &mut impl FnMut() -> EntityId,
) {
    let mut exchanges = || {
        said.iter()
            .map(|said| Exchange {
                id: ExchangeId::from_entity(new_id()),
                prompt: said.prompt.map(|(speaker, text)| Prompt {
                    speaker,
                    text: text.into(),
                }),
                response: said.response(),
            })
            .collect()
    };
    match (content, part) {
        (ItemContent::Psalm { psalm, .. }, Part::Refrain) => {
            psalm.refrain = said.first().map(|said| said.text.to_owned());
        }
        (ItemContent::Reading { reading, .. }, Part::Acclamation) => {
            reading.acclamation = said.first().map(|said| said.response());
        }
        (ItemContent::Reading { reading, .. }, Part::Opening) => {
            reading.exchanges.opening = exchanges();
        }
        (ItemContent::Reading { reading, .. }, Part::Closing) => {
            reading.exchanges.closing = exchanges();
        }
        _ => {}
    }
}

/// What a reading has that its place does not take.
pub(super) fn reading_reasons(content: &ItemContent, reading: &ImportReading) -> Vec<Reason> {
    let psalm = matches!(content, ItemContent::Psalm { .. });
    let titled = psalm && reading.title.is_some();
    titled
        .then_some(Reason::TitleWithoutPlace)
        .into_iter()
        .collect()
}

/// What a response has that its place does not take or Ordo does not know.
pub(super) fn response_reasons(response: &ImportResponse, part: Part) -> Vec<Reason> {
    let mut reasons = Vec::new();
    match (&response.prompt, &response.prompt_speaker) {
        (Some(_), _) if !part.is_list() => reasons.push(Reason::PromptWithoutPlace),
        (Some(_), Some(Named::Other(_))) => reasons.push(Reason::UnknownPromptSpeaker),
        (None, Some(_)) => reasons.push(Reason::PromptSpeakerWithoutPrompt),
        _ => {}
    }
    match response.speaker {
        Some(Named::Other(_)) => reasons.push(Reason::UnknownSpeaker),
        Some(Named::Known(speaker))
            if part == Part::Refrain && speaker != ResponseSpeaker::default() =>
        {
            reasons.push(Reason::SpeakerWithoutPlace);
        }
        _ => {}
    }
    reasons
}
