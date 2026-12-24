//! The Cues a Mass plan gives, in the order they are presented.
//!
//! Nothing is measured or drawn here. A text is divided at its blank lines only,
//! and every projected text and private text is borrowed from the plan or from
//! the Library content the caller hands in.

use std::collections::BTreeMap;

use UnavailableReason::Lacks;

use crate::civil::CivilDate;
use crate::identity::{
    ArrangementId, ExchangeId, GeneralPresentationId, ManagedAssetId, MassItemId, MassPlanId,
    OccurrenceId, PresentationSlideId, PsalmVerseId, ResponseEntryId, RevisionId, SectionId,
    SequenceCueId,
};
use crate::mass_planning::items::{
    ChosenSong, CueContent, EntrySource, ItemContent, PlanItem, PsalmContent, ReadingContent,
    SequenceCue, SongContent,
};
use crate::mass_planning::plans::{Gap, LinkedEntry, MassPlan, MassPlanError, MassPlans};
use crate::mass_planning::templates::{Outcome, Requirement};
use crate::pagination::{slide_body, slides};
use crate::private_text::PrivateText;
use crate::reusable_content::{
    Exchange, PresentationContent, PresentationFinding, Prompt, PromptSpeaker, Response,
    ResponseContent, ResponseFinding, ResponseSpeaker, SlideContent,
};
use crate::song_library::ArrangementLyrics;

/// Library content the caller looked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Loaded<T> {
    /// It was read.
    Found(T),
    /// It is there but cannot be read.
    Unreadable,
}

/// What the Library gives a Song item.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LibrarySong<'a> {
    /// The title its identification Cue shows.
    pub title: &'a str,
    /// The credits below the title.
    pub credits: Option<&'a str>,
    /// The sections and Sequence.
    pub lyrics: &'a ArrangementLyrics,
}

/// The Library content a plan uses. What is not listed is missing.
///
/// An entry is listed under the revision the plan binds, so content of another
/// revision is never shown for it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LibraryContent<'a> {
    /// Arrangements, also those an item has its own copy of: the title and
    /// credits may still be the Library's.
    pub arrangements: BTreeMap<ArrangementId, Loaded<LibrarySong<'a>>>,
    /// Responses and prayers.
    pub responses: BTreeMap<(ResponseEntryId, RevisionId), Loaded<&'a ResponseContent>>,
    /// General Presentations.
    pub presentations:
        BTreeMap<(GeneralPresentationId, RevisionId), Loaded<&'a PresentationContent>>,
}

/// One Cue of a plan, before anything is drawn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanCue<'a> {
    /// Where it comes from. No two Cues of a plan share a place.
    pub place: CuePlace,
    /// What it does to Program.
    pub output: CueOutput<'a>,
    /// Words for the operator only.
    pub private: Option<&'a PrivateText>,
}

/// Where in a plan a Cue comes from. It stays the same when other parts of the
/// plan are added, moved or removed.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum CuePlace {
    /// The Celebration-title Cue, which belongs to no item.
    CelebrationTitle,
    /// A Mass item.
    Item {
        item: MassItemId,
        part: CuePart,
        /// Which Slide of that part.
        slide: SlidePosition,
    },
}

/// The part of a Mass item a Cue comes from.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum CuePart {
    /// The item itself: a Hold, a Blackout, or content that is missing as a
    /// whole.
    Whole,
    /// The identification of a Song.
    SongIdentification,
    /// One occurrence in the Sequence of a Song.
    Occurrence(OccurrenceId),
    /// The refrain before the first verse.
    OpeningRefrain,
    /// A verse of the Psalm.
    Verse(PsalmVerseId),
    /// The refrain after this verse.
    RefrainAfter(PsalmVerseId),
    /// The prompt of an exchange.
    Prompt(ExchangeId),
    /// The response of an exchange.
    Response(ExchangeId),
    /// The title and reference of a Reading.
    ReadingIdentification,
    /// The acclamation before the passage.
    Acclamation,
    /// The passage of a Reading, also while it is read without being shown.
    Passage,
    /// A Slide of a General Presentation.
    Slide(PresentationSlideId),
    /// A Cue of a Custom sequence.
    SequenceCue(SequenceCueId),
}

/// Which Slide of a part. Both numbers count from 0.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SlidePosition {
    /// Among the Slides the blank lines of the text make.
    pub slide: usize,
    /// Among the pieces of that Slide. It is 0 here. A caller that divides a
    /// [`ProjectedText`] because it is too tall repeats the Cue for each piece and
    /// counts here, so the rest of the place stays.
    pub piece: usize,
}

/// What a Cue does to Program when it is taken live.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CueOutput<'a> {
    /// Shows this content.
    Project(Projected<'a>),
    /// Black, while the operator waits for the private words of the Cue.
    OperatorTrigger {
        /// Who says them.
        speaker: PromptSpeaker,
    },
    /// Black, as a checkpoint. The next Cue goes live as usual.
    Hold,
    /// Leaves Program unchanged.
    Wait,
    /// Enters the Blackout state, which stays until the operator ends it.
    Blackout,
    /// The content cannot be shown, so the Cue cannot go live.
    Unavailable(UnavailableReason),
}

/// Why the content of a Cue cannot be shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnavailableReason {
    /// Whether the item takes part is not known (Decision 75).
    Unresolved,
    /// Nothing was chosen or written yet.
    NothingChosen,
    /// The Library does not have the content at the revision the plan uses.
    MissingFromLibrary,
    /// The Library content cannot be read.
    Unreadable,
    /// The Sequence places a section that does not exist.
    UnknownSection(SectionId),
    /// This was not written yet.
    Lacks(Gap),
}

/// What the congregation is shown. A private text cannot be put here.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Projected<'a> {
    /// The Celebration title.
    CelebrationTitle {
        /// The plan's own title, or the Celebration's.
        title: &'a str,
        /// The date of the Celebration, to be written in the plan's language.
        date: CivilDate,
    },
    /// The title of a Song.
    SongIdentification {
        title: &'a str,
        credits: Option<&'a str>,
    },
    /// Words of a Song.
    Lyrics {
        /// The name of the section.
        label: Option<&'a str>,
        text: ProjectedText<'a>,
    },
    /// A response of the congregation.
    Response {
        /// The resolved header.
        header: Option<&'a str>,
        /// Who says it. It is not drawn.
        speaker: ResponseSpeaker,
        text: ProjectedText<'a>,
    },
    /// What names a Reading. At least one of the two is present.
    ReadingIdentification {
        title: Option<&'a str>,
        reference: Option<&'a str>,
    },
    /// A passage, or a verse of the Psalm.
    ReadingPassage {
        reference: Option<&'a str>,
        text: ProjectedText<'a>,
    },
    /// The refrain of the Psalm.
    Psalm {
        /// The resolved header.
        header: Option<&'a str>,
        reference: Option<&'a str>,
        text: ProjectedText<'a>,
    },
    /// A text Slide.
    GeneralText {
        header: Option<&'a str>,
        text: ProjectedText<'a>,
        footer: Option<&'a str>,
    },
    /// An image Slide.
    GeneralImage {
        image: ManagedAssetId,
        header: Option<&'a str>,
        caption: Option<&'a str>,
    },
}

/// Lines without a blank one between them, at least one Slide's worth.
///
/// They may not fit on one Slide. Only a caller that can measure them knows; it
/// divides them away from the interface thread and counts the pieces in
/// [`SlidePosition::piece`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectedText<'a>(&'a str);

impl<'a> ProjectedText<'a> {
    /// The lines as typed, for pagination.
    pub fn authored(self) -> &'a str {
        self.0
    }

    /// The lines as one Slide draws them.
    pub fn body(self) -> String {
        slides(self.0)
            .iter()
            .map(|slide| slide_body(self.0, slide))
            .collect()
    }

    /// The Slides the blank lines of `text` make.
    fn split(text: &'a str) -> impl Iterator<Item = Self> {
        slides(text)
            .into_iter()
            .filter_map(move |slide| text.get(slide.range).map(Self))
    }
}

impl MassPlans {
    /// Every Cue of one plan: the Celebration title when it is on, then the
    /// items in order.
    pub fn cues<'a>(
        &'a self,
        id: MassPlanId,
        library: &LibraryContent<'a>,
    ) -> Result<Vec<PlanCue<'a>>, MassPlanError> {
        let plan = self.plan(id)?;
        let mut cues = Vec::new();
        if plan.title_cue().enabled {
            let celebration = self.celebration(plan.celebration())?;
            cues.push(PlanCue {
                place: CuePlace::CelebrationTitle,
                output: CueOutput::Project(Projected::CelebrationTitle {
                    title: self.title_of(id)?,
                    date: celebration.details().date,
                }),
                private: None,
            });
        }
        for section in plan.sections().sections() {
            for item in section.items() {
                cues.extend(flatten_item(plan, item, library)?);
            }
        }
        Ok(cues)
    }
}

impl MassPlan {
    /// The Cues of one item. An item that is left out has none, and neither has
    /// an optional one nobody filled.
    pub fn item_cues<'a>(
        &'a self,
        item: MassItemId,
        library: &LibraryContent<'a>,
    ) -> Result<Vec<PlanCue<'a>>, MassPlanError> {
        let item = self
            .sections()
            .item(item)
            .ok_or(MassPlanError::UnknownItem(item))?;
        flatten_item(self, item, library)
    }
}

fn flatten_item<'a>(
    plan: &'a MassPlan,
    item: &'a PlanItem,
    library: &LibraryContent<'a>,
) -> Result<Vec<PlanCue<'a>>, MassPlanError> {
    let mut cues = ItemCues {
        plan,
        item: item.id(),
        cues: Vec::new(),
    };
    match item.inclusion().effective() {
        Outcome::Omitted => {}
        Outcome::Unresolved => cues.unavailable(CuePart::Whole, UnavailableReason::Unresolved),
        // An optional item nobody filled is not intended to show anything (Decision 35).
        Outcome::Included
            if *item.requirement() == Requirement::Optional && item.content().is_empty() => {}
        Outcome::Included => cues.add_content(item, library)?,
    }
    Ok(cues.cues)
}

/// The listed content, or why there is none.
fn find<K: Ord, T: Copy>(listed: &BTreeMap<K, Loaded<T>>, key: &K) -> Result<T, UnavailableReason> {
    match listed.get(key) {
        Some(Loaded::Found(content)) => Ok(*content),
        Some(Loaded::Unreadable) => Err(UnavailableReason::Unreadable),
        None => Err(UnavailableReason::MissingFromLibrary),
    }
}

/// The Cues of one item, as they are found.
struct ItemCues<'a> {
    plan: &'a MassPlan,
    item: MassItemId,
    cues: Vec<PlanCue<'a>>,
}

impl<'a> ItemCues<'a> {
    fn push(
        &mut self,
        part: CuePart,
        slide: usize,
        output: CueOutput<'a>,
        private: Option<&'a PrivateText>,
    ) {
        self.cues.push(PlanCue {
            place: CuePlace::Item {
                item: self.item,
                part,
                slide: SlidePosition { slide, piece: 0 },
            },
            output,
            private: private.filter(|text| !text.is_blank()),
        });
    }

    fn unavailable(&mut self, part: CuePart, reason: UnavailableReason) {
        self.push(part, 0, CueOutput::Unavailable(reason), None);
    }

    /// One Cue for each Slide of `text`, or an unavailable one when it is blank.
    fn text(
        &mut self,
        part: CuePart,
        text: &'a str,
        blank: UnavailableReason,
        private: Option<&'a PrivateText>,
        show: impl Fn(ProjectedText<'a>) -> Projected<'a>,
    ) {
        let before = self.cues.len();
        for (slide, text) in ProjectedText::split(text).enumerate() {
            self.push(part, slide, CueOutput::Project(show(text)), private);
        }
        if self.cues.len() == before {
            self.push(part, 0, CueOutput::Unavailable(blank), private);
        }
    }

    fn add_content(
        &mut self,
        item: &'a PlanItem,
        library: &LibraryContent<'a>,
    ) -> Result<(), MassPlanError> {
        let label = Some(item.title());
        match item.content() {
            ItemContent::Reading { reading, .. } => self.reading(reading),
            ItemContent::Hold => self.push(CuePart::Whole, 0, CueOutput::Hold, label),
            ItemContent::Blackout => self.push(CuePart::Whole, 0, CueOutput::Blackout, label),
            content if content.is_empty() => {
                self.unavailable(CuePart::Whole, UnavailableReason::NothingChosen);
            }
            ItemContent::Song(song) => self.song(song, library),
            ItemContent::Psalm { psalm, .. } => {
                let header = self.plan.header_for(self.item, None)?;
                self.psalm(psalm, header);
            }
            ItemContent::Response { source, .. } => self.response(source, library)?,
            ItemContent::GeneralPresentation { context, source } => {
                self.presentation(source, context.as_ref(), library);
            }
            ItemContent::CustomSequence(cues) => self.sequence(cues),
        }
        Ok(())
    }

    fn song(&mut self, content: &'a SongContent, library: &LibraryContent<'a>) {
        let Some(song) = &content.song else {
            return self.unavailable(CuePart::Whole, UnavailableReason::NothingChosen);
        };
        let own = &content.identification;
        let (title, credits) = (own.title.as_deref(), own.credits.as_deref());
        let (named, lyrics) = match song {
            ChosenSong::Own(lyrics) => {
                let title = title.ok_or(Lacks(Gap::NoTitle));
                (title.map(|title| (title, credits)), Ok(lyrics))
            }
            ChosenSong::Library { arrangement, copy } => {
                let listed = find(&library.arrangements, arrangement);
                let named = match (title, credits) {
                    (Some(title), Some(_)) => Ok((title, credits)),
                    _ => listed.map(|song| (title.unwrap_or(song.title), credits.or(song.credits))),
                };
                let lyrics = match copy {
                    Some(copy) => Ok(&copy.lyrics),
                    None => listed.map(|song| song.lyrics),
                };
                (named, lyrics)
            }
        };
        if own.shown {
            let part = CuePart::SongIdentification;
            match named {
                Ok((title, credits)) => {
                    let shown = Projected::SongIdentification { title, credits };
                    self.push(part, 0, CueOutput::Project(shown), None);
                }
                // The Cue that stands for the lyrics says it once.
                Err(_) if lyrics.is_err() => {}
                Err(reason) => self.unavailable(part, reason),
            }
        }
        match lyrics {
            Ok(lyrics) => self.lyrics(lyrics),
            Err(reason) => self.unavailable(CuePart::Whole, reason),
        }
    }

    fn lyrics(&mut self, lyrics: &'a ArrangementLyrics) {
        if lyrics.sequence.is_empty() {
            self.unavailable(CuePart::Whole, Lacks(Gap::EmptySequence));
        }
        for occurrence in &lyrics.sequence {
            let part = CuePart::Occurrence(occurrence.id);
            let id = occurrence.section;
            let Some(section) = lyrics.sections.iter().find(|section| section.id == id) else {
                self.unavailable(part, UnavailableReason::UnknownSection(id));
                continue;
            };
            let label = section.label.as_deref();
            let blank = Lacks(Gap::NoLyrics(id));
            self.text(part, &section.lyrics, blank, None, |text| {
                Projected::Lyrics { label, text }
            });
        }
    }

    fn psalm(&mut self, psalm: &'a PsalmContent, header: Option<&'a str>) {
        let reference = psalm.reference.as_deref();
        let refrain = psalm.refrain.as_deref().unwrap_or_default();
        let show = |text| Projected::Psalm {
            header,
            reference,
            text,
        };
        let unwritten = Lacks(Gap::NoRefrain);
        self.text(CuePart::OpeningRefrain, refrain, unwritten, None, show);
        if psalm.projected && psalm.verses.is_empty() {
            self.unavailable(CuePart::Whole, Lacks(Gap::NoVerses));
        }
        for (position, verse) in psalm.verses.iter().enumerate() {
            let part = CuePart::Verse(verse.id);
            if psalm.projected {
                let blank = Lacks(Gap::BlankVerse {
                    verse: verse.id,
                    position,
                });
                self.text(part, verse.text.for_operator(), blank, None, |text| {
                    Projected::ReadingPassage { reference, text }
                });
            } else {
                self.push(part, 0, CueOutput::Wait, Some(&verse.text));
            }
            let part = CuePart::RefrainAfter(verse.id);
            self.text(part, refrain, unwritten, None, show);
        }
    }

    fn exchanges(&mut self, exchanges: &'a [Exchange], header: Option<&'a str>) {
        for exchange in exchanges {
            if let Some(prompt) = &exchange.prompt {
                self.prompt(CuePart::Prompt(exchange.id), prompt);
            }
            let blank = Lacks(Gap::Response(ResponseFinding::BlankResponse(exchange.id)));
            let part = CuePart::Response(exchange.id);
            self.said(part, &exchange.response, header, blank);
        }
    }

    fn prompt(&mut self, part: CuePart, prompt: &'a Prompt) {
        let speaker = prompt.speaker;
        let output = CueOutput::OperatorTrigger { speaker };
        self.push(part, 0, output, Some(&prompt.text));
    }

    fn said(
        &mut self,
        part: CuePart,
        response: &'a Response,
        header: Option<&'a str>,
        blank: UnavailableReason,
    ) {
        let speaker = response.speaker;
        self.text(part, &response.text, blank, None, |text| {
            Projected::Response {
                header,
                speaker,
                text,
            }
        });
    }

    /// The header of a response that has no choice of its own.
    fn response_header(&self) -> Option<&'a str> {
        self.plan.details().response_header.as_deref()
    }

    /// A Reading without title, reference and passage still has its exchanges;
    /// one unavailable Cue stands for the rest.
    ///
    /// While a private passage is read the congregation sees the title. An
    /// acclamation replaced it, so it is shown again in the passage's place.
    fn reading(&mut self, reading: &'a ReadingContent) {
        let header = self.response_header();
        self.exchanges(&reading.exchanges.opening, header);
        let (title, reference) = (reading.title.as_deref(), reading.reference.as_deref());
        let named = title.is_some() || reference.is_some();
        let started = named || reading.text.is_some();
        let identification = if named {
            CueOutput::Project(Projected::ReadingIdentification { title, reference })
        } else {
            CueOutput::Unavailable(Lacks(Gap::NoTitle))
        };
        if started {
            let part = CuePart::ReadingIdentification;
            self.push(part, 0, identification.clone(), None);
        } else {
            self.unavailable(CuePart::Whole, UnavailableReason::NothingChosen);
        }
        if let Some(acclamation) = &reading.acclamation {
            let blank = UnavailableReason::NothingChosen;
            self.said(CuePart::Acclamation, acclamation, header, blank);
        }
        if reading.projected && started {
            let passage = reading.projected_passage().unwrap_or_default();
            let blank = Lacks(Gap::NoPassage);
            self.text(CuePart::Passage, passage, blank, None, |text| {
                Projected::ReadingPassage { reference, text }
            });
        } else if started {
            let output = match reading.acclamation {
                Some(_) => identification,
                None => CueOutput::Wait,
            };
            self.push(CuePart::Passage, 0, output, reading.text.as_ref());
        }
        self.exchanges(&reading.exchanges.closing, header);
    }

    fn response(
        &mut self,
        source: &'a EntrySource<ResponseEntryId, ResponseContent>,
        library: &LibraryContent<'a>,
    ) -> Result<(), MassPlanError> {
        let (content, revision) =
            match linked(source, &library.responses, self.plan, LinkedEntry::Response) {
                Ok(found) => found,
                Err(reason) => {
                    self.unavailable(CuePart::Whole, reason);
                    return Ok(());
                }
            };
        let shown = revision.map(|revision| (revision, &content.header));
        let header = self.plan.header_for(self.item, shown)?;
        if content.exchanges.is_empty() {
            let gap = Gap::Response(ResponseFinding::NoExchange);
            self.unavailable(CuePart::Whole, Lacks(gap));
        }
        self.exchanges(&content.exchanges, header);
        Ok(())
    }

    fn presentation(
        &mut self,
        source: &'a EntrySource<GeneralPresentationId, PresentationContent>,
        context: Option<&'a PrivateText>,
        library: &LibraryContent<'a>,
    ) {
        let reason = match linked(
            source,
            &library.presentations,
            self.plan,
            LinkedEntry::Presentation,
        ) {
            Ok((content, _)) if !content.slides.is_empty() => {
                for slide in &content.slides {
                    let blank = Lacks(Gap::Presentation(match slide.content {
                        SlideContent::Text { .. } => PresentationFinding::BlankBody(slide.id),
                        SlideContent::Image { .. } => PresentationFinding::NoImage(slide.id),
                    }));
                    self.slide(CuePart::Slide(slide.id), &slide.content, blank, context);
                }
                return;
            }
            Ok(_) => Lacks(Gap::Presentation(PresentationFinding::NoSlide)),
            Err(reason) => reason,
        };
        self.push(CuePart::Whole, 0, CueOutput::Unavailable(reason), context);
    }

    /// The description of an image is not projected, so it is left out.
    fn slide(
        &mut self,
        part: CuePart,
        content: &'a SlideContent,
        blank: UnavailableReason,
        private: Option<&'a PrivateText>,
    ) {
        match content {
            SlideContent::Text {
                header,
                body,
                footer,
            } => self.text(part, body, blank, private, |text| Projected::GeneralText {
                header: header.as_deref(),
                text,
                footer: footer.as_deref(),
            }),
            SlideContent::Image {
                image,
                header,
                caption,
                ..
            } => {
                let output = match image {
                    Some(image) => CueOutput::Project(Projected::GeneralImage {
                        image: *image,
                        header: header.as_deref(),
                        caption: caption.as_deref(),
                    }),
                    None => CueOutput::Unavailable(blank),
                };
                self.push(part, 0, output, private);
            }
        }
    }

    fn sequence(&mut self, cues: &'a [SequenceCue]) {
        for (position, cue) in cues.iter().enumerate() {
            let part = CuePart::SequenceCue(cue.id);
            let blank = Lacks(Gap::BlankCue {
                cue: cue.id,
                position,
            });
            let (output, label) = match &cue.content {
                CueContent::Response { header, response } => {
                    let header = header.over(self.response_header());
                    self.said(part, response, header, blank);
                    continue;
                }
                CueContent::Slide(slide) => {
                    self.slide(part, slide, blank, None);
                    continue;
                }
                CueContent::Prompt(prompt) => {
                    self.prompt(part, prompt);
                    continue;
                }
                CueContent::Wait { label } => (CueOutput::Wait, label),
                CueContent::Hold { label } => (CueOutput::Hold, label),
                CueContent::Blackout { label } => (CueOutput::Blackout, label),
            };
            self.push(part, 0, output, label.as_ref());
        }
    }
}

/// The content an item shows, with its revision when it is the Library's.
fn linked<'a, E: Copy + Ord, C>(
    source: &'a EntrySource<E, C>,
    listed: &BTreeMap<(E, RevisionId), Loaded<&'a C>>,
    plan: &MassPlan,
    entry: impl Fn(E) -> LinkedEntry,
) -> Result<(&'a C, Option<RevisionId>), UnavailableReason> {
    match source {
        EntrySource::Unset => Err(UnavailableReason::NothingChosen),
        EntrySource::Changed { content, .. } | EntrySource::Own(content) => Ok((content, None)),
        EntrySource::Linked(id) => {
            let bound = plan.bindings().get(&entry(*id));
            let revision = *bound.ok_or(UnavailableReason::MissingFromLibrary)?;
            Ok((find(listed, &(*id, revision))?, Some(revision)))
        }
    }
}
