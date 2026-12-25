//! T3.13a acceptance tests for the readiness of a Mass plan.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::*;
use domain::identity::{
    ExchangeId, ManagedAssetId, MassItemId, MassTemplateId, OccurrenceId, PresentationSlideId,
    PsalmVerseId, ResponseEntryId, SectionId, SequenceCueId, ThemeId,
};
use domain::mass_planning::{
    ChosenSong, CueContent, CueOutput, CuePart, CuePlace, EntrySource, Gap, HeaderChoice,
    Identification, ItemContent, LibraryContent, LibrarySong, LibrarySource, Loaded, MassPlan,
    MassPlans, MassTemplateDraft, MassTemplates, Outcome, Override, PictureCheck, PlanCue,
    PlanItem, PsalmContent, PsalmVerse, Readiness, ReadinessCause, ReadinessChecks,
    ReadinessCounts, ReadinessFinding, ReadinessGroup, ReadinessOwner, ReadinessSources,
    ReadinessState, ReadingContent, ReadingExchanges, ReadingRole, Requirement, ScheduleError,
    Season, SequenceCue, SlideCheck, SlidePosition, SongContent, SongCopy, TemplateItem,
    TemplateItemKind, ThemeCheck, ThemeOwner, ThemeProblem, ThemeState, TitleAppearance, TitleCue,
    UnavailableReason, Unchecked,
};
use domain::reusable_content::{
    Exchange, LiturgicalRole, PresentationContent, PresentationFinding, PresentationSlide, Prompt,
    PromptSpeaker, Response, ResponseContent, ResponseFinding, ResponseSpeaker, SlideContent,
};
use domain::song_library::{ArrangementLyrics, OccurrenceDraft, SectionDraft};
use domain::themes::{Background, ContrastLevel, DegradedCause, FocalPoint, Rgb, ordo_black};

use ReadinessCause::{
    ArchivedSource, CannotDraw, DoesNotFit, EmptyPlan, MissingCharacters, NeedsReview, NoTemplate,
    PictureUnusable, RuleChanged, ScheduleMismatch, TitleContrast, TitlePicture, Unavailable,
    Unfinished, WrittenButNotShown,
};
use UnavailableReason::{Lacks, MissingFromLibrary, NothingChosen, Unreadable, Unresolved};

const MASS: u16 = 71;
const OTHER: u16 = 72;

const GOOD: SlideCheck = SlideCheck::Drawn {
    fits: true,
    missing_characters: false,
};
const TOO_LARGE: SlideCheck = SlideCheck::Drawn {
    fits: false,
    missing_characters: false,
};

fn section(n: u16) -> SectionId {
    SectionId::from_entity(entity(n))
}

fn occurrence(n: u16) -> OccurrenceId {
    OccurrenceId::from_entity(entity(n))
}

fn exchange_id(n: u16) -> ExchangeId {
    ExchangeId::from_entity(entity(n))
}

fn verse_id(n: u16) -> PsalmVerseId {
    PsalmVerseId::from_entity(entity(n))
}

fn slide_id(n: u16) -> PresentationSlideId {
    PresentationSlideId::from_entity(entity(n))
}

fn picture(n: u16) -> ManagedAssetId {
    ManagedAssetId::from_entity(entity(n))
}

/// Section 1 of two Slides, section 2, section 1 again, and section 3 unused.
fn lyrics(first: &str, second: &str) -> ArrangementLyrics {
    ArrangementLyrics {
        sections: vec![
            SectionDraft::labeled(section(1), "Verse", first),
            SectionDraft::labeled(section(2), "Chorus", second),
            SectionDraft::labeled(section(3), "Unused", ""),
        ],
        sequence: vec![
            OccurrenceDraft::new(occurrence(1), section(1)),
            OccurrenceDraft::new(occurrence(2), section(2)),
            OccurrenceDraft::new(occurrence(3), section(1)),
        ],
    }
}

fn good_lyrics() -> ArrangementLyrics {
    lyrics("One\n\nTwo", "Alleluia")
}

fn song(song: Option<ChosenSong>) -> ItemContent {
    ItemContent::Song(SongContent {
        song,
        ..SongContent::default()
    })
}

fn library_song() -> ItemContent {
    song(Some(ChosenSong::library(arrangement(1))))
}

fn copied_song(lyrics: ArrangementLyrics) -> ItemContent {
    song(Some(ChosenSong::Library {
        arrangement: arrangement(1),
        copy: Some(SongCopy {
            base: revision(800),
            lyrics,
        }),
    }))
}

fn reading(title: Option<&str>, text: Option<&str>, projected: bool) -> ItemContent {
    ItemContent::Reading {
        role: None,
        own_exchanges: false,
        reading: ReadingContent {
            title: title.map(str::to_owned),
            text: text.map(Into::into),
            projected,
            ..ReadingContent::default()
        },
    }
}

fn good_reading() -> ItemContent {
    reading(Some("Unang Pagbasa"), Some("Sa sinugdan"), false)
}

fn psalm(refrain: Option<&str>, verses: &[&str], projected: bool) -> ItemContent {
    ItemContent::Psalm {
        header: HeaderChoice::Inherit,
        psalm: PsalmContent {
            reference: Some("Ps 128".into()),
            refrain: refrain.map(str::to_owned),
            verses: verses
                .iter()
                .zip(1..)
                .map(|(text, n)| PsalmVerse {
                    id: verse_id(n),
                    text: (*text).into(),
                })
                .collect(),
            projected,
        },
    }
}

fn said(text: &str) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Other,
        language: "Cebuano".into(),
        header: HeaderChoice::Inherit,
        exchanges: vec![Exchange {
            id: exchange_id(1),
            prompt: None,
            response: Response {
                speaker: ResponseSpeaker::All,
                text: text.into(),
            },
        }],
    }
}

fn response(source: EntrySource<ResponseEntryId, ResponseContent>) -> ItemContent {
    ItemContent::Response {
        header: HeaderChoice::Inherit,
        chosen: false,
        source,
    }
}

fn linked_response() -> ItemContent {
    response(EntrySource::Linked(ResponseEntryId::from_entity(entity(
        900,
    ))))
}

fn slides(contents: Vec<SlideContent>) -> ItemContent {
    ItemContent::GeneralPresentation {
        context: None,
        source: EntrySource::Own(PresentationContent {
            slides: contents
                .into_iter()
                .zip(1..)
                .map(|(content, n)| PresentationSlide {
                    id: slide_id(n),
                    auto_play_seconds: None,
                    content,
                })
                .collect(),
            ..PresentationContent::default()
        }),
    }
}

fn image(n: Option<u16>) -> SlideContent {
    SlideContent::Image {
        image: n.map(picture),
        header: None,
        caption: None,
        description: None,
    }
}

fn blank_prompt() -> ItemContent {
    ItemContent::CustomSequence(vec![SequenceCue {
        id: SequenceCueId::from_entity(entity(1)),
        content: CueContent::Prompt(Prompt {
            speaker: PromptSpeaker::Deacon,
            text: "".into(),
        }),
    }])
}

/// Checks found by what was looked at, as a caller should keep them.
#[derive(Default)]
struct Checks {
    slides: BTreeMap<(String, ThemeId), SlideCheck>,
    pictures: BTreeMap<ManagedAssetId, PictureCheck>,
    themes: BTreeMap<ThemeId, ThemeCheck>,
    title: Option<(String, ContrastLevel)>,
}

fn content_of(cue: &PlanCue) -> String {
    format!("{:?}", cue.output)
}

impl ReadinessChecks for Checks {
    fn slide(&self, cue: &PlanCue, theme: ThemeId) -> Option<SlideCheck> {
        self.slides.get(&(content_of(cue), theme)).copied()
    }

    fn picture(&self, image: ManagedAssetId) -> Option<PictureCheck> {
        self.pictures.get(&image).copied()
    }

    fn theme(&self, theme: ThemeId) -> Option<ThemeCheck> {
        self.themes.get(&theme).copied()
    }

    fn title_contrast(
        &self,
        title: &PlanCue,
        theme: ThemeId,
        background: &Background,
    ) -> Option<ContrastLevel> {
        let (seen, level) = self.title.as_ref()?;
        (*seen == format!("{} {theme} {background:?}", content_of(title))).then_some(*level)
    }
}

/// A plan and all that is known around it.
struct Parish {
    plans: MassPlans,
    lyrics: ArrangementLyrics,
    entry: ResponseContent,
    /// Whether the Library has the content, can read it, or neither.
    listed: Option<bool>,
    archived: BTreeSet<LibrarySource>,
    templates: MassTemplates,
    themes: BTreeMap<ThemeId, ThemeState>,
    checks: Checks,
    next: u16,
}

impl Parish {
    /// Plan 2, made from a template without items, with these items numbered
    /// from 100. It shows Theme 71 and nothing was checked yet.
    fn unchecked(contents: Vec<ItemContent>) -> Self {
        let mut plans = plans_with_a_sunday();
        from_template(&mut plans, 2, &template(500, "Cebuano", vec![]));
        let mut parish = Self {
            plans,
            lyrics: good_lyrics(),
            entry: said("Kaluy-i kami"),
            listed: Some(true),
            archived: BTreeSet::new(),
            templates: MassTemplates::new(),
            themes: [
                (theme(MASS), ThemeState::Available),
                (theme(OTHER), ThemeState::Available),
            ]
            .into(),
            checks: Checks::default(),
            next: 3000,
        };
        let revision = parish.revision();
        parish
            .plans
            .set_mass_theme(plan_id(2), revision, Some(theme(MASS)), &[])
            .expect("Mass Theme");
        let revision = parish.revision();
        let section = parish.plan().sections().sections()[0].id();
        parish
            .plans
            .edit_sections(plan_id(2), revision, &latest(), |sections| {
                for (index, content) in contents.into_iter().enumerate() {
                    let id = item_id(100 + index as u16);
                    let item = PlanItem::added(id, "Item".into(), content).expect("item");
                    sections.add_item(section, index, item)?;
                }
                Ok(())
            })
            .expect("items");
        parish
    }

    /// The same, with everything checked and good.
    fn with(contents: Vec<ItemContent>) -> Self {
        let mut parish = Self::unchecked(contents);
        parish.check_all();
        parish
    }

    fn revision(&mut self) -> domain::identity::RevisionId {
        self.next += 1;
        revision(self.next)
    }

    fn plan(&self) -> &MassPlan {
        self.plans.plan(plan_id(2)).expect("plan")
    }

    /// Gives everything that is still unknown a good result.
    fn check_all(&mut self) {
        for unchecked in self.readiness().unchecked {
            match unchecked {
                Unchecked::Slide(place) => {
                    self.check_slide(place, GOOD);
                }
                Unchecked::Picture(image) => {
                    self.checks.pictures.insert(image, PictureCheck::Usable);
                }
                Unchecked::Theme(theme) => {
                    self.checks.themes.insert(theme, good_theme());
                }
                Unchecked::TitleContrast => self.check_title(ContrastLevel::Good),
            }
        }
    }

    /// The content of the Cue at a place, and the Theme it is shown with.
    fn seen(&self, at: CuePlace) -> (String, ThemeId) {
        let library = self.library();
        let cues = self.plans.cues(plan_id(2), &library).expect("cues");
        let cue = cues.iter().find(|cue| cue.place == at).expect("Cue");
        let owner = match at {
            CuePlace::CelebrationTitle => ThemeOwner::TitleCue,
            CuePlace::Item { item, .. } => ThemeOwner::Item(item),
        };
        let themes = self
            .plan()
            .shown_themes(theme(OTHER), |_| ThemeState::Available);
        let (_, shown) = themes.iter().find(|(own, _)| *own == owner).expect("Theme");
        (content_of(cue), shown.theme)
    }

    fn check_slide(&mut self, at: CuePlace, check: SlideCheck) {
        let seen = self.seen(at);
        self.checks.slides.insert(seen, check);
    }

    fn check_title(&mut self, level: ContrastLevel) {
        let (content, theme) = self.seen(CuePlace::CelebrationTitle);
        let TitleAppearance::Background(background) = &self.plan().title_cue().appearance else {
            panic!("a title without its own background");
        };
        let seen = format!("{content} {theme} {background:?}");
        self.checks.title = Some((seen, level));
    }

    fn set_reading(&mut self, item: MassItemId, reading: ReadingContent) {
        let revision = self.revision();
        self.plans
            .set_reading(plan_id(2), revision, item, reading)
            .expect("Reading");
    }

    fn set_theme(&mut self, item: MassItemId, own: ThemeId) {
        let revision = self.revision();
        self.plans
            .set_item_theme(plan_id(2), revision, item, Some(own))
            .expect("Theme");
    }

    fn library(&self) -> LibraryContent<'_> {
        let Some(readable) = self.listed else {
            return LibraryContent::default();
        };
        let song = LibrarySong {
            title: "Dalaygon",
            credits: None,
            lyrics: &self.lyrics,
        };
        let entry = ResponseEntryId::from_entity(entity(900));
        let (song, entry_content) = if readable {
            (Loaded::Found(song), Loaded::Found(&self.entry))
        } else {
            (Loaded::Unreadable, Loaded::Unreadable)
        };
        LibraryContent {
            arrangements: [(arrangement(1), song)].into(),
            responses: [((entry, revision(9000)), entry_content)].into(),
            ..LibraryContent::default()
        }
    }

    fn readiness(&self) -> Readiness {
        let library = self.library();
        self.plans
            .readiness(plan_id(2), &self.sources(&library))
            .expect("readiness")
    }

    fn sources<'a>(&'a self, library: &'a LibraryContent<'a>) -> ReadinessSources<'a> {
        ReadinessSources {
            library,
            archived: &self.archived,
            templates: &self.templates,
            parish_default: theme(OTHER),
            themes: &self.themes,
            checks: &self.checks,
        }
    }

    fn state(&self) -> Option<ReadinessState> {
        self.readiness().state()
    }

    /// The owner, cause and count of every finding.
    fn found(&self) -> Vec<(ReadinessOwner, ReadinessCause, usize)> {
        let findings = self.readiness().findings;
        findings
            .iter()
            .map(|finding| (finding.owner, finding.cause, finding.count))
            .collect()
    }

    fn set_item(&mut self, n: u16, content: ItemContent) {
        let revision = self.revision();
        let section = self.plan().sections().sections()[0].id();
        self.plans
            .edit_sections(plan_id(2), revision, &latest(), |sections| {
                let index = sections.sections()[0].items().len();
                let item = PlanItem::added(item_id(n), "Item".into(), content).expect("item");
                sections.add_item(section, index, item)
            })
            .expect("item");
    }

    fn override_item(&mut self, item: MassItemId, choice: Option<Override>) {
        let revision = self.revision();
        self.plans
            .set_override(plan_id(2), revision, item, choice)
            .expect("override");
    }

    fn set_title(&mut self, appearance: TitleAppearance, enabled: bool) {
        let cue = TitleCue {
            enabled,
            title: None,
            appearance,
        };
        let revision = self.revision();
        self.plans
            .set_title_cue(plan_id(2), revision, cue)
            .expect("title");
    }

    fn move_celebration(&mut self, day: &str, season: Option<Season>) {
        let revision = self.revision();
        self.plans
            .edit_celebration(
                celebration_id(1),
                revision,
                details(day, "Holy Family", season),
            )
            .expect("Celebration");
    }
}

fn good_theme() -> ThemeCheck {
    ThemeCheck {
        picture: PictureCheck::Usable,
        contrast: ContrastLevel::Good,
    }
}

fn item(n: u16) -> ReadinessOwner {
    ReadinessOwner::Item(item_id(n))
}

fn place(n: u16, part: CuePart, slide: usize) -> CuePlace {
    CuePlace::Item {
        item: item_id(n),
        part,
        slide: SlidePosition { slide, piece: 0 },
    }
}

fn theme_problem(n: u16, problem: ThemeProblem) -> ReadinessCause {
    ReadinessCause::Theme {
        theme: theme(n),
        problem,
    }
}

/// The only finding of a plan of one item, whatever its count.
fn only(content: ItemContent) -> (ReadinessCause, usize) {
    match Parish::with(vec![content]).found()[..] {
        [(owner, cause, count)] => {
            assert_eq!(owner, item(100));
            (cause, count)
        }
        ref found => panic!("not one finding: {found:?}"),
    }
}

/// Every unavailable Cue has an Incomplete finding of its item, and every
/// Incomplete finding is explained by a Cue that is unavailable, cannot be
/// drawn or lacks its picture, or by a plan without Cues.
fn assert_incomplete_matches_the_cues(parish: &Parish) {
    let library = parish.library();
    let cues = parish.plans.cues(plan_id(2), &library).expect("cues");
    let findings = parish.readiness().findings;
    let owner = |place| match place {
        CuePlace::CelebrationTitle => ReadinessOwner::Plan,
        CuePlace::Item { item, .. } => ReadinessOwner::Item(item),
    };
    for cue in &cues {
        if let CueOutput::Unavailable(reason) = cue.output {
            let explains = |finding: &&ReadinessFinding| {
                finding.owner == owner(cue.place) && finding.cause == Unavailable(reason)
            };
            assert_eq!(findings.iter().filter(explains).count(), 1, "{cue:?}");
        }
    }
    let incomplete = findings
        .iter()
        .filter(|finding| finding.cause.group() == ReadinessGroup::Incomplete);
    for finding in incomplete {
        if finding.cause == EmptyPlan {
            assert!(
                cues.iter()
                    .all(|cue| cue.place == CuePlace::CelebrationTitle)
            );
            continue;
        }
        let cue = cues
            .iter()
            .find(|cue| Some(cue.place) == finding.place)
            .unwrap_or_else(|| panic!("no Cue for {finding:?}"));
        match finding.cause {
            Unavailable(reason) => assert_eq!(cue.output, CueOutput::Unavailable(reason)),
            _ => assert!(matches!(cue.output, CueOutput::Project(_))),
        }
    }
}

#[test]
fn a_plan_with_everything_in_place_is_ready() {
    let parish = Parish::with(vec![
        library_song(),
        good_reading(),
        psalm(Some("Bulahan"), &["Usa", "Duha"], true),
        linked_response(),
        slides(vec![image(Some(5))]),
        ItemContent::Hold,
        ItemContent::Blackout,
    ]);
    assert_eq!(parish.readiness().findings, []);
    assert_eq!(parish.readiness().unchecked, []);
    assert_eq!(parish.state(), Some(ReadinessState::Ready));
}

#[test]
fn what_was_not_checked_is_named_and_the_plan_is_not_called_ready() {
    let mut parish = Parish::unchecked(vec![slides(vec![
        image(Some(5)),
        image(Some(5)),
        image(Some(6)),
    ])]);
    let slide = |n| Unchecked::Slide(place(100, CuePart::Slide(slide_id(n)), 0));
    assert_eq!(
        parish.readiness().unchecked,
        [
            Unchecked::Slide(CuePlace::CelebrationTitle),
            Unchecked::Theme(theme(MASS)),
            Unchecked::Picture(picture(5)),
            slide(1),
            slide(2),
            Unchecked::Picture(picture(6)),
            slide(3),
        ]
    );
    assert_eq!(parish.state(), None);

    // One unknown is enough, also beside a warning.
    parish.check_all();
    let last = parish.seen(place(100, CuePart::Slide(slide_id(3)), 0));
    parish.checks.slides.remove(&last);
    let first = place(100, CuePart::Slide(slide_id(1)), 0);
    parish.check_slide(first, TOO_LARGE);
    assert_eq!(parish.state(), None);

    // What is known to be incomplete is so whatever the rest gives.
    parish.check_slide(first, SlideCheck::CannotDraw);
    assert_eq!(parish.state(), Some(ReadinessState::Incomplete));
}

#[test]
fn an_item_nobody_filled_is_incomplete_once_whatever_it_lacks() {
    let empty_reading = reading(None, None, true);
    for content in [
        song(None),
        empty_reading,
        response(EntrySource::Unset),
        ItemContent::CustomSequence(vec![]),
    ] {
        assert_eq!(only(content), (Unavailable(NothingChosen), 1));
    }
}

#[test]
fn library_content_that_is_missing_or_unreadable_is_incomplete() {
    for (listed, reason) in [(None, MissingFromLibrary), (Some(false), Unreadable)] {
        let mut parish = Parish::with(vec![library_song(), linked_response()]);
        parish.listed = listed;
        assert_eq!(
            parish.found(),
            [
                (item(100), Unavailable(reason), 1),
                (item(101), Unavailable(reason), 1),
            ]
        );
        assert_eq!(parish.state(), Some(ReadinessState::Incomplete));
    }
}

#[test]
fn blank_content_is_one_finding_with_the_number_of_places_it_is_missing_from() {
    let blank_verse = Lacks(Gap::NoLyrics(section(1)));
    assert_eq!(
        only(copied_song(lyrics(" ", "Alleluia"))),
        (Unavailable(blank_verse), 2)
    );
    assert_eq!(
        only(psalm(None, &["Usa", "Duha"], false)),
        (Unavailable(Lacks(Gap::NoRefrain)), 3)
    );
    assert_eq!(
        only(reading(Some("Ebanghelyo"), None, true)),
        (Unavailable(Lacks(Gap::NoPassage)), 1)
    );
    let no_words = Gap::Response(ResponseFinding::BlankResponse(exchange_id(1)));
    assert_eq!(
        only(response(EntrySource::Own(said("")))),
        (Unavailable(Lacks(no_words)), 1)
    );
    let no_image = Gap::Presentation(PresentationFinding::NoImage(slide_id(1)));
    assert_eq!(
        only(slides(vec![image(None)])),
        (Unavailable(Lacks(no_image)), 1)
    );

    // The Library's own lyrics are judged alike.
    let mut parish = Parish::with(vec![library_song()]);
    parish.lyrics = lyrics("", "Alleluia");
    assert_eq!(parish.found(), [(item(100), Unavailable(blank_verse), 2)]);
}

#[test]
fn missing_words_the_congregation_would_not_see_are_a_warning_at_their_place() {
    let verse = Gap::BlankVerse {
        verse: verse_id(2),
        position: 1,
    };
    let own = ItemContent::Song(SongContent {
        moment: None,
        identification: Identification {
            shown: false,
            ..Identification::default()
        },
        song: Some(ChosenSong::Own(good_lyrics())),
    });
    let prompt = Gap::BlankCue {
        cue: SequenceCueId::from_entity(entity(1)),
        position: 0,
    };
    for (content, gap, part) in [
        (
            reading(Some("Ebanghelyo"), None, false),
            Gap::NoPassage,
            CuePart::Passage,
        ),
        (
            psalm(Some("Bulahan"), &["Usa", ""], false),
            verse,
            CuePart::Verse(verse_id(2)),
        ),
        (own, Gap::NoTitle, CuePart::Whole),
        (
            blank_prompt(),
            prompt,
            CuePart::SequenceCue(SequenceCueId::from_entity(entity(1))),
        ),
    ] {
        let parish = Parish::with(vec![content]);
        assert_eq!(
            parish.readiness().findings,
            [ReadinessFinding {
                owner: item(100),
                place: Some(place(100, part, 0)),
                cause: Unfinished(gap),
                count: 1,
            }]
        );
        assert_eq!(parish.state(), Some(ReadinessState::ReadyWithWarnings));
    }
}

#[test]
fn a_section_that_does_not_fit_is_one_warning_with_its_occurrences() {
    let mut parish = Parish::with(vec![library_song()]);
    // The second Slide of both occurrences of section 1, and the first of one.
    for (n, slide) in [(1, 0), (1, 1), (3, 1)] {
        let place = place(100, CuePart::Occurrence(occurrence(n)), slide);
        parish.check_slide(place, TOO_LARGE);
    }
    assert_eq!(
        parish.readiness().findings,
        [ReadinessFinding {
            owner: item(100),
            place: Some(place(100, CuePart::Occurrence(occurrence(1)), 0)),
            cause: DoesNotFit,
            count: 2,
        }]
    );
    assert_eq!(parish.state(), Some(ReadinessState::ReadyWithWarnings));

    // Another section is another finding.
    let chorus = place(100, CuePart::Occurrence(occurrence(2)), 0);
    parish.check_slide(chorus, TOO_LARGE);
    assert_eq!(
        parish.found(),
        [(item(100), DoesNotFit, 2), (item(100), DoesNotFit, 1)]
    );
}

#[test]
fn a_refrain_that_does_not_fit_is_one_warning_and_a_title_belongs_to_the_plan() {
    let mut parish = Parish::with(vec![psalm(Some("Bulahan"), &["Usa", "Duha"], false)]);
    for check in parish.checks.slides.values_mut() {
        *check = TOO_LARGE;
    }
    assert_eq!(
        parish.found(),
        [
            (ReadinessOwner::Plan, DoesNotFit, 1),
            (item(100), DoesNotFit, 3)
        ]
    );
}

#[test]
fn a_slide_that_cannot_be_drawn_or_lacks_its_picture_is_incomplete() {
    let mut parish = Parish::with(vec![good_reading(), slides(vec![image(Some(5))])]);
    let title = place(100, CuePart::ReadingIdentification, 0);
    parish.check_slide(title, SlideCheck::CannotDraw);
    let cause = DegradedCause::Missing;
    parish
        .checks
        .pictures
        .insert(picture(5), PictureCheck::Unusable(cause));
    let unusable = PictureUnusable {
        image: picture(5),
        cause,
    };
    assert_eq!(
        parish.found(),
        [(item(100), CannotDraw, 1), (item(101), unusable, 1)]
    );
    assert_incomplete_matches_the_cues(&parish);
}

#[test]
fn an_archived_source_is_a_warning_and_stays_presentable() {
    let mut parish = Parish::with(vec![library_song(), linked_response()]);
    let song = LibrarySource::Arrangement(arrangement(1));
    let entry = LibrarySource::Entry(response_entry(900));
    parish.archived = [song, entry].into();
    assert_eq!(
        parish.found(),
        [
            (item(100), ArchivedSource(song), 1),
            (item(101), ArchivedSource(entry), 1)
        ]
    );
    assert_eq!(parish.state(), Some(ReadinessState::ReadyWithWarnings));
}

#[test]
fn a_theme_is_one_warning_however_many_items_show_it() {
    let mut parish = Parish::with(vec![good_reading(), ItemContent::Hold, good_reading()]);
    let cause = DegradedCause::Corrupt;
    parish.checks.themes.insert(
        theme(MASS),
        ThemeCheck {
            picture: PictureCheck::Unusable(cause),
            contrast: ContrastLevel::TooLow,
        },
    );
    // The title Cue and the two Readings; a Hold shows no Theme.
    let picture = theme_problem(MASS, ThemeProblem::Picture(cause));
    let contrast = theme_problem(MASS, ThemeProblem::LowContrast(ContrastLevel::TooLow));
    assert_eq!(
        parish.found(),
        [
            (ReadinessOwner::Plan, picture, 3),
            (ReadinessOwner::Plan, contrast, 3)
        ]
    );
    for (state, problem) in [
        (Some(ThemeState::Archived), ThemeProblem::Archived),
        (Some(ThemeState::Unreadable), ThemeProblem::Unreadable),
        (None, ThemeProblem::Missing),
    ] {
        parish.checks.themes.insert(theme(MASS), good_theme());
        match state {
            Some(state) => parish.themes.insert(theme(MASS), state),
            None => parish.themes.remove(&theme(MASS)),
        };
        let expected = theme_problem(MASS, problem);
        assert_eq!(parish.found(), [(ReadinessOwner::Plan, expected, 3)]);
        assert_eq!(parish.state(), Some(ReadinessState::ReadyWithWarnings));
    }
}

#[test]
fn a_theme_only_an_item_chose_is_the_items_and_the_built_in_one_needs_no_check() {
    let mut parish = Parish::with(vec![good_reading(), good_reading(), ItemContent::Hold]);
    for (n, own) in [(101, theme(OTHER)), (102, theme(99))] {
        parish.set_theme(item_id(n), own);
        parish.check_all();
    }
    // Theme 99 does not exist, but the Hold does not show it.
    parish.themes.remove(&theme(OTHER));
    let missing = theme_problem(OTHER, ThemeProblem::Missing);
    assert_eq!(parish.found(), [(item(101), missing, 1)]);

    let revision = parish.revision();
    parish
        .plans
        .set_mass_theme(plan_id(2), revision, Some(ordo_black().id()), &[])
        .expect("Theme");
    parish.checks.themes.clear();
    assert_eq!(parish.found(), [(item(101), missing, 1)]);
    let unchecked = parish.readiness().unchecked;
    assert!(
        unchecked
            .iter()
            .all(|what| matches!(what, Unchecked::Slide(_))),
        "{unchecked:?}"
    );
}

#[test]
fn the_title_cues_own_picture_falls_back_with_a_warning() {
    let mut parish = Parish::with(vec![good_reading()]);
    let background = own_background();
    parish.set_title(TitleAppearance::Background(background.clone()), true);
    assert_eq!(
        parish.readiness().unchecked,
        [Unchecked::Picture(picture(6)), Unchecked::TitleContrast]
    );
    parish.check_title(ContrastLevel::Good);
    let cause = DegradedCause::Missing;
    parish
        .checks
        .pictures
        .insert(picture(6), PictureCheck::Unusable(cause));
    assert_eq!(
        parish.found(),
        [(ReadinessOwner::Plan, TitlePicture(cause), 1)]
    );
    // A title Cue that is off shows nothing.
    parish.set_title(TitleAppearance::Background(background), false);
    assert_eq!(parish.found(), []);
}

#[test]
fn a_schedule_that_no_longer_fits_is_a_warning_of_the_plan() {
    let mut parish = Parish::with(vec![good_reading()]);
    parish.move_celebration("2027-01-10", Some(Season::Christmas));
    assert_eq!(
        parish.readiness().findings,
        [ReadinessFinding {
            owner: ReadinessOwner::Plan,
            place: None,
            cause: ScheduleMismatch(ScheduleError::OtherDay),
            count: 1,
        }]
    );
    parish.move_celebration(SUNDAY, Some(Season::Christmas));
    assert_eq!(parish.state(), Some(ReadinessState::Ready));
}

/// Plan 2 with a Gloria slot omitted in Lent and an optional Song slot.
fn conditional() -> Parish {
    let mut parish = Parish::unchecked(vec![]);
    let template = template(
        700,
        "Cebuano",
        vec![
            song_slot(710, "Gloria", omit_in_lent()),
            song_slot(711, "Meditation", Requirement::Optional),
            reading_slot(712, "First Reading", ReadingRole::FirstReading),
        ],
    );
    parish.plans = plans_with_a_sunday();
    from_template(&mut parish.plans, 2, &template);
    let revision = parish.revision();
    parish
        .plans
        .set_mass_theme(plan_id(2), revision, Some(theme(MASS)), &[])
        .expect("Theme");
    parish.check_all();
    parish
}

#[test]
fn an_unresolved_rule_is_incomplete_and_a_changed_one_is_a_warning() {
    let mut parish = conditional();
    let [gloria, _, first] = ids(parish.plan())[..] else {
        panic!("three items");
    };
    let empty = |id| (ReadinessOwner::Item(id), Unavailable(NothingChosen), 1);
    assert_eq!(parish.found(), [empty(gloria), empty(first)]);

    // The rule cannot tell without a season; the plan still holds the old result.
    parish.move_celebration(SUNDAY, None);
    let found = parish.found();
    assert_eq!(found[..2], [empty(gloria), empty(first)]);
    let [(owner, RuleChanged(now), 1)] = found[2..] else {
        panic!("one changed rule: {found:?}");
    };
    assert_eq!(
        (owner, now.outcome),
        (ReadinessOwner::Item(gloria), Outcome::Unresolved)
    );

    let revision = parish.revision();
    parish
        .plans
        .accept_rule_result(plan_id(2), revision, gloria)
        .expect("accept");
    let unresolved = (ReadinessOwner::Item(gloria), Unavailable(Unresolved), 1);
    assert_eq!(parish.found(), [unresolved, empty(first)]);
    assert_incomplete_matches_the_cues(&parish);
}

#[test]
fn an_omitted_item_gives_nothing_until_its_rule_says_otherwise() {
    let mut parish = conditional();
    let [gloria, _, first] = ids(parish.plan())[..] else {
        panic!("three items");
    };
    parish.override_item(first, Some(Override::Omit));
    parish.move_celebration(SUNDAY, Some(Season::Lent));
    let revision = parish.revision();
    parish
        .plans
        .accept_rule_result(plan_id(2), revision, gloria)
        .expect("accept");
    assert_eq!(parish.found(), [(ReadinessOwner::Plan, EmptyPlan, 1)]);

    parish.move_celebration(SUNDAY, Some(Season::Christmas));
    let [_, (owner, RuleChanged(now), 1)] = parish.found()[..] else {
        panic!("one changed rule: {:?}", parish.found());
    };
    assert_eq!(
        (owner, now.outcome),
        (ReadinessOwner::Item(gloria), Outcome::Included)
    );
}

#[test]
fn text_written_for_one_mass_is_a_review_warning_after_reuse_until_it_is_reviewed() {
    let mut parish = Parish::with(vec![
        library_song(),
        slides(vec![SlideContent::Text {
            header: None,
            body: "Bake sale".into(),
            footer: None,
        }]),
    ]);
    assert_eq!(parish.found(), []);
    let revision = parish.revision();
    parish
        .plans
        .create_celebration(
            celebration_id(9),
            revision,
            details("2027-01-03", "Epiphany", Some(Season::Christmas)),
        )
        .expect("Celebration");
    let new = new_plan(8, schedule("2027-01-03", "09:00", false));
    parish
        .plans
        .reuse(plan_id(2), celebration_id(9), new, source(8000))
        .expect("reuse");
    let notice = ids(parish.plans.plan(plan_id(8)).expect("plan"))[1];
    let review = |parish: &Parish| -> Vec<_> {
        let library = parish.library();
        let findings = parish
            .plans
            .readiness(plan_id(8), &parish.sources(&library))
            .expect("readiness")
            .findings;
        findings
            .iter()
            .filter(|finding| finding.cause == NeedsReview)
            .map(|finding| (finding.owner, finding.cause.group()))
            .collect()
    };
    let expected = (ReadinessOwner::Item(notice), ReadinessGroup::Review);
    assert_eq!(review(&parish), [expected]);

    let revision = parish.revision();
    parish
        .plans
        .clear_review(plan_id(8), revision, notice)
        .expect("review");
    assert_eq!(review(&parish), []);
}

#[test]
fn a_review_mark_is_a_warning_except_on_an_optional_item_nobody_filled() {
    let mut parish = conditional();
    let revision = parish.revision();
    parish
        .plans
        .create_celebration(
            celebration_id(9),
            revision,
            details("2027-01-03", "Epiphany", Some(Season::Christmas)),
        )
        .expect("Celebration");
    let new = new_plan(8, schedule("2027-01-03", "09:00", false));
    parish
        .plans
        .reuse(plan_id(2), celebration_id(9), new, source(8000))
        .expect("reuse");
    let library = LibraryContent::default();
    let sources = ReadinessSources {
        library: &library,
        archived: &parish.archived,
        templates: &parish.templates,
        parish_default: theme(OTHER),
        themes: &parish.themes,
        checks: &parish.checks,
    };
    let first = ids(parish.plans.plan(plan_id(8)).expect("plan"))[2];
    let marked: Vec<_> = parish
        .plans
        .readiness(plan_id(8), &sources)
        .expect("readiness")
        .findings
        .iter()
        .filter(|finding| finding.cause == NeedsReview)
        .map(|finding| finding.owner)
        .collect();
    assert_eq!(marked, [ReadinessOwner::Item(first)]);
}

#[test]
fn an_empty_plan_without_a_template_says_both() {
    let mut parish = Parish::unchecked(vec![]);
    parish.plans = plans_with_a_sunday();
    parish
        .plans
        .create_empty(
            celebration_id(1),
            new_plan(2, sunday_morning()),
            "Cebuano",
            &common::parish(),
            source(2000),
        )
        .expect("plan");
    let plan = ReadinessOwner::Plan;
    assert_eq!(
        parish.found(),
        [(plan, EmptyPlan, 1), (plan, NoTemplate, 1)]
    );

    // A template of another language is no help.
    add_template(&mut parish.templates, 600, "English");
    assert_eq!(
        parish.found(),
        [(plan, EmptyPlan, 1), (plan, NoTemplate, 1)]
    );
    add_template(&mut parish.templates, 601, "Cebuano");
    assert_eq!(parish.found(), [(plan, EmptyPlan, 1)]);
    parish.templates = MassTemplates::new();
    assert_eq!(parish.found().len(), 2);
    // Once something is in it, nobody needs a template any more.
    parish.set_item(100, ItemContent::Hold);
    assert_eq!(parish.found(), []);
}

/// The first template of a language is its fallback.
fn add_template(templates: &mut MassTemplates, n: u16, language: &str) {
    let sections = template(n, language, vec![]).sections().clone();
    let id = MassTemplateId::from_entity(entity(n));
    let draft = MassTemplateDraft::new(format!("Template {n}"), language, sections);
    templates.create(id, revision(n), draft).expect("template");
}

/// A plan with every kind of fault at once.
fn everything_wrong() -> Parish {
    let mut parish = Parish::unchecked(vec![
        reading(Some("Ebanghelyo"), None, false),
        song(None),
        copied_song(lyrics("", "Alleluia")),
        linked_response(),
        psalm(None, &["Usa", ""], true),
        slides(vec![image(None), image(Some(5)), image(Some(6))]),
        library_song(),
        reading(None, Some("Sa sinugdan"), true),
    ]);
    parish.check_all();
    parish.listed = Some(false);
    parish.archived = [LibrarySource::Entry(response_entry(900))].into();
    let unusable = PictureCheck::Unusable(DegradedCause::Corrupt);
    parish.checks.pictures.insert(picture(5), unusable);
    let undrawn = place(105, CuePart::Slide(slide_id(3)), 0);
    parish.check_slide(undrawn, SlideCheck::CannotDraw);
    let large = place(107, CuePart::Passage, 0);
    parish.check_slide(large, TOO_LARGE);
    parish.themes.insert(theme(MASS), ThemeState::Archived);
    parish.move_celebration("2027-01-10", Some(Season::Christmas));
    parish
}

#[test]
fn every_unavailable_cue_has_its_finding_and_no_incomplete_finding_lacks_a_cue() {
    let mut parish = everything_wrong();
    assert_incomplete_matches_the_cues(&parish);
    for listed in [None, Some(true)] {
        parish.listed = listed;
        assert_incomplete_matches_the_cues(&parish);
    }
    assert_incomplete_matches_the_cues(&Parish::unchecked(vec![]));
}

#[test]
fn findings_are_grouped_and_follow_the_plan_and_then_the_outline() {
    let parish = everything_wrong();
    let readiness = parish.readiness();
    let plan = ReadinessOwner::Plan;
    let owners = |group| -> Vec<ReadinessOwner> {
        readiness
            .findings
            .iter()
            .filter(|finding| finding.cause.group() == group)
            .map(|finding| finding.owner)
            .collect()
    };
    assert!(
        readiness
            .findings
            .is_sorted_by_key(|finding| finding.cause.group())
    );
    assert_eq!(
        owners(ReadinessGroup::Incomplete),
        [
            item(101),
            item(102),
            item(102),
            item(103),
            item(104),
            item(104),
            item(105),
            item(105),
            item(105),
            item(106),
            item(107),
        ]
    );
    assert_eq!(
        owners(ReadinessGroup::Review),
        [plan, plan, item(100), item(103), item(107)]
    );
    assert_eq!(
        readiness.counts(),
        ReadinessCounts {
            incomplete: 11,
            review: 5,
        }
    );
}

#[test]
fn a_finding_goes_when_its_cause_is_fixed() {
    let mut parish = Parish::with(vec![library_song()]);
    parish.lyrics = lyrics("", "Alleluia");
    assert_eq!(parish.state(), Some(ReadinessState::Incomplete));
    // Written now, but nobody has seen whether it fits.
    parish.lyrics = lyrics("One\n\nTwo\n\nThree", "Alleluia");
    assert_eq!(parish.found(), []);
    assert_eq!(parish.state(), None);
    parish.check_all();
    assert_eq!(parish.state(), Some(ReadinessState::Ready));
}

#[test]
fn characters_without_a_glyph_are_a_warning_of_their_own_also_when_the_slide_fits() {
    let mut parish = Parish::with(vec![library_song()]);
    let verse = place(100, CuePart::Occurrence(occurrence(1)), 0);
    for (fits, expected) in [
        (true, vec![(item(100), MissingCharacters, 2)]),
        (
            false,
            vec![
                (item(100), DoesNotFit, 2),
                (item(100), MissingCharacters, 2),
            ],
        ),
    ] {
        let check = SlideCheck::Drawn {
            fits,
            missing_characters: true,
        };
        parish.check_slide(verse, check);
        assert_eq!(parish.found(), expected);
        assert_eq!(parish.state(), Some(ReadinessState::ReadyWithWarnings));
    }
}

#[test]
fn a_title_on_its_own_background_is_judged_on_that_and_not_on_the_themes() {
    let mut parish = Parish::with(vec![good_reading()]);
    parish.set_title(TitleAppearance::Background(own_background()), true);
    parish.check_all();
    assert_eq!(parish.state(), Some(ReadinessState::Ready));

    parish.check_title(ContrastLevel::Warning);
    let hard_to_read = (
        ReadinessOwner::Plan,
        TitleContrast(ContrastLevel::Warning),
        1,
    );
    assert_eq!(parish.found(), [hard_to_read]);

    // Only the Reading shows the Theme's own background.
    let bad = ThemeCheck {
        picture: PictureCheck::Unusable(DegradedCause::Missing),
        contrast: ContrastLevel::TooLow,
    };
    parish.checks.themes.insert(theme(MASS), bad);
    let of_theme = |problem, count| (ReadinessOwner::Plan, theme_problem(MASS, problem), count);
    assert_eq!(
        parish.found(),
        [
            hard_to_read,
            of_theme(ThemeProblem::Picture(DegradedCause::Missing), 1),
            of_theme(ThemeProblem::LowContrast(ContrastLevel::TooLow), 1),
        ]
    );
    // The rest of its look is still the Theme's.
    parish.themes.remove(&theme(MASS));
    assert_eq!(
        parish.found(),
        [hard_to_read, of_theme(ThemeProblem::Missing, 2)]
    );
}

fn own_background() -> Background {
    Background::Image {
        asset: picture(6),
        focal: FocalPoint::new(50, 50).expect("focal"),
        overlay: None,
        fallback: Rgb::BLACK,
    }
}

#[test]
fn a_check_counts_only_for_the_words_and_theme_it_was_made_with() {
    let mut parish = Parish::with(vec![good_reading()]);
    let title = place(100, CuePart::ReadingIdentification, 0);
    let unchecked = [Unchecked::Slide(title)];
    // The Cue keeps its place when its words change.
    parish.set_reading(
        item_id(100),
        ReadingContent {
            title: Some("Ikaduhang Pagbasa".into()),
            text: Some("Sa sinugdan".into()),
            ..ReadingContent::default()
        },
    );
    assert_eq!(parish.readiness().unchecked, unchecked);
    parish.check_all();
    assert_eq!(parish.state(), Some(ReadinessState::Ready));

    parish.checks.themes.insert(theme(OTHER), good_theme());
    parish.set_theme(item_id(100), theme(OTHER));
    assert_eq!(parish.readiness().unchecked, unchecked);
}

#[test]
fn a_theme_an_item_chose_becomes_the_plans_when_the_plan_shows_it_too() {
    let mut parish = Parish::with(vec![good_reading(), good_reading()]);
    parish.set_title(TitleAppearance::Inherit, false);
    parish.set_theme(item_id(100), theme(OTHER));
    parish.themes.remove(&theme(OTHER));
    let finding = |owner, place, count| ReadinessFinding {
        owner,
        place,
        cause: theme_problem(OTHER, ThemeProblem::Missing),
        count,
    };
    let title = place(100, CuePart::ReadingIdentification, 0);
    assert_eq!(
        parish.readiness().findings,
        [finding(item(100), Some(title), 1)]
    );
    let revision = parish.revision();
    parish
        .plans
        .set_mass_theme(plan_id(2), revision, Some(theme(OTHER)), &[])
        .expect("Theme");
    assert_eq!(
        parish.readiness().findings,
        [finding(ReadinessOwner::Plan, None, 2)]
    );
}

#[test]
fn an_inherited_theme_is_the_plans_without_a_place_also_when_only_an_item_shows_it() {
    let mut parish = Parish::with(vec![good_reading()]);
    parish.set_title(TitleAppearance::Inherit, false);
    parish.themes.remove(&theme(MASS));
    assert_eq!(
        parish.readiness().findings,
        [ReadinessFinding {
            owner: ReadinessOwner::Plan,
            place: None,
            cause: theme_problem(MASS, ThemeProblem::Missing),
            count: 1,
        }]
    );
}

#[test]
fn a_theme_only_a_title_that_is_off_would_show_gives_nothing() {
    let mut parish = Parish::with(vec![ItemContent::Hold]);
    parish.themes.remove(&theme(MASS));
    let missing = theme_problem(MASS, ThemeProblem::Missing);
    assert_eq!(parish.found(), [(ReadinessOwner::Plan, missing, 1)]);
    parish.set_title(TitleAppearance::Inherit, false);
    assert_eq!(parish.found(), []);
}

#[test]
fn the_archived_source_of_an_omitted_item_gives_nothing() {
    let mut parish = Parish::with(vec![library_song(), good_reading()]);
    let song = LibrarySource::Arrangement(arrangement(1));
    parish.archived = [song].into();
    assert_eq!(parish.found(), [(item(100), ArchivedSource(song), 1)]);
    parish.override_item(item_id(100), Some(Override::Omit));
    assert_eq!(parish.found(), []);
}

/// Plan 2 with a Hold and an optional Reading slot whose template gives it an
/// exchange. The Reading has a review mark, as after Reuse.
fn optional_reading() -> (Parish, MassItemId) {
    let mut parish = Parish::unchecked(vec![]);
    let exchanges = ReadingExchanges {
        opening: said("Ug uban kanimo").exchanges,
        closing: vec![],
    };
    let kind = TemplateItemKind::ReadingSlot {
        role: ReadingRole::SecondReading,
        exchanges,
    };
    let slot = TemplateItem::new(item_id(710), "Second", Requirement::Optional, kind);
    let hold = TemplateItem::new(
        item_id(711),
        "Hold",
        Requirement::Always,
        TemplateItemKind::Hold,
    );
    let items = vec![slot.expect("slot"), hold.expect("hold")];
    let mut plans = plans_with_a_sunday();
    plans
        .create_celebration(
            celebration_id(9),
            revision(9),
            details(SUNDAY, "Another", Some(Season::Christmas)),
        )
        .expect("Celebration");
    let new = new_plan(8, sunday_morning());
    plans
        .create_from_template(
            celebration_id(9),
            new,
            &template(700, "Cebuano", items),
            &common::parish(),
            &latest(),
            source(8000),
        )
        .expect("plan");
    plans
        .reuse(
            plan_id(8),
            celebration_id(1),
            new_plan(2, sunday_morning()),
            source(2000),
        )
        .expect("reuse");
    parish.plans = plans;
    parish.check_all();
    let reading = ids(parish.plan())[0];
    (parish, reading)
}

#[test]
fn an_optional_reading_gives_nothing_until_words_are_written_that_nobody_would_see() {
    let (mut parish, reading) = optional_reading();
    assert!(items(parish.plan())[0].needs_review());
    assert_eq!(parish.found(), []);

    let from_template = reading_of(items(parish.plan())[0]).clone();
    let hidden = [(ReadinessOwner::Item(reading), WrittenButNotShown, 1)];
    let acclaimed = ReadingContent {
        acclamation: Some(said("Himaya kanimo").exchanges.remove(0).response),
        ..from_template.clone()
    };
    parish.set_reading(reading, acclaimed);
    assert_eq!(parish.found(), hidden);
    assert_eq!(parish.state(), Some(ReadinessState::ReadyWithWarnings));
    parish.override_item(reading, Some(Override::Omit));
    assert_eq!(parish.found(), []);
    parish.override_item(reading, None);

    parish.set_reading(reading, from_template.clone());
    assert_eq!(parish.found(), []);
    let mut changed = from_template.clone();
    changed.exchanges.opening[0].response.text = "Ug sa imong espiritu".into();
    parish.set_reading(reading, changed.clone());
    assert_eq!(parish.found(), hidden);

    changed.title = Some("Ikaduhang Pagbasa".into());
    changed.text = Some("Mga igsoon".into());
    parish.set_reading(reading, changed);
    assert_eq!(parish.found(), []);
}

#[test]
fn an_unresolved_item_still_names_what_its_words_lack() {
    let mut parish = conditional();
    let gloria = ids(parish.plan())[0];
    let revision = parish.revision();
    parish
        .plans
        .set_own_lyrics(plan_id(2), revision, gloria, lyrics("", "Alleluia"))
        .expect("lyrics");
    parish.move_celebration(SUNDAY, None);
    let revision = parish.revision();
    parish
        .plans
        .accept_rule_result(plan_id(2), revision, gloria)
        .expect("accept");
    let owner = ReadinessOwner::Item(gloria);
    let found = parish.found();
    assert!(found.contains(&(owner, Unavailable(Unresolved), 1)));
    let blank = Unfinished(Gap::NoLyrics(section(1)));
    assert!(found.contains(&(owner, blank, 1)), "{found:?}");
}

#[test]
fn a_changed_rule_is_not_reported_while_the_operators_choice_stands() {
    let mut parish = conditional();
    let gloria = ids(parish.plan())[0];
    let changed = |parish: &Parish| {
        let found = parish.found();
        found
            .iter()
            .filter(|(_, cause, _)| matches!(cause, RuleChanged(_)))
            .count()
    };
    parish.move_celebration(SUNDAY, Some(Season::Lent));
    assert_eq!(changed(&parish), 1);
    for choice in [Override::Include, Override::Omit] {
        parish.override_item(gloria, Some(choice));
        assert_eq!(changed(&parish), 0);
    }
    parish.override_item(gloria, None);
    assert_eq!(changed(&parish), 1);
}
