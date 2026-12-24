//! T3.9b acceptance tests for the Cues a Mass plan gives, in order.

mod common;

use std::collections::BTreeSet;

use common::*;
use domain::identity::{
    ExchangeId, GeneralPresentationId, ManagedAssetId, OccurrenceId, PresentationSlideId,
    PsalmVerseId, ResponseEntryId, SectionId, SequenceCueId,
};
use domain::mass_planning::{
    ChosenSong, CueContent, CueOutput, CuePart, CuePlace, EntrySource, Gap, HeaderChoice,
    Identification, ItemContent, LibraryContent, LibrarySong, Loaded, MassPlan, MassPlanError,
    MassPlans, Override, PlanCue, PlanItem, Projected, PsalmContent, PsalmVerse, ReadingContent,
    ReadingExchanges, ReadingRole, Requirement, SequenceCue, SlidePosition, SongContent, SongCopy,
    TemplateItem, TemplateItemKind, TitleCue, UnavailableReason,
};
use domain::reusable_content::{
    Exchange, LiturgicalRole, PresentationContent, PresentationFinding, PresentationSlide, Prompt,
    PromptSpeaker, Response, ResponseContent, ResponseFinding, ResponseSpeaker, SlideContent,
};
use domain::song_library::{ArrangementLyrics, OccurrenceDraft, SectionDraft, Step};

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

fn cue_id(n: u16) -> SequenceCueId {
    SequenceCueId::from_entity(entity(n))
}

fn said(text: &str) -> Response {
    Response {
        speaker: ResponseSpeaker::All,
        text: text.into(),
    }
}

fn prompt(text: &str) -> Prompt {
    Prompt {
        speaker: PromptSpeaker::Deacon,
        text: text.into(),
    }
}

fn exchange(n: u16, called: Option<&str>, answer: &str) -> Exchange {
    Exchange {
        id: exchange_id(n),
        prompt: called.map(prompt),
        response: said(answer),
    }
}

/// A verse of two Slides, then a chorus, the verse again and the chorus again.
fn lyrics() -> ArrangementLyrics {
    ArrangementLyrics {
        sections: vec![
            SectionDraft::labeled(section(1), "Verse", "One\n\nTwo \nthree"),
            SectionDraft::labeled(section(2), "Chorus", "Alleluia"),
        ],
        sequence: vec![
            OccurrenceDraft::new(occurrence(1), section(1)),
            OccurrenceDraft::new(occurrence(2), section(2)),
            OccurrenceDraft::new(occurrence(3), section(1)),
            OccurrenceDraft::new(occurrence(4), section(2)),
        ],
    }
}

fn library_song(lyrics: &ArrangementLyrics) -> LibraryContent<'_> {
    let song = LibrarySong {
        title: "Dalaygon",
        credits: Some("Villanueva"),
        lyrics,
    };
    LibraryContent {
        arrangements: [(arrangement(1), Loaded::Found(song))].into(),
        ..LibraryContent::default()
    }
}

fn song(identification: Identification, song: ChosenSong) -> ItemContent {
    ItemContent::Song(SongContent {
        moment: None,
        identification,
        song: Some(song),
    })
}

fn library_item() -> ItemContent {
    song(
        Identification::default(),
        ChosenSong::library(arrangement(1)),
    )
}

fn response_entry_id(n: u16) -> ResponseEntryId {
    ResponseEntryId::from_entity(entity(n))
}

fn presentation_id(n: u16) -> GeneralPresentationId {
    GeneralPresentationId::from_entity(entity(n))
}

fn words(header: HeaderChoice, exchanges: Vec<Exchange>) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Other,
        language: "Cebuano".into(),
        header,
        exchanges,
    }
}

fn response_item(
    header: HeaderChoice,
    source: EntrySource<ResponseEntryId, ResponseContent>,
) -> ItemContent {
    ItemContent::Response {
        header,
        chosen: false,
        source,
    }
}

fn presentation_item(
    source: EntrySource<GeneralPresentationId, PresentationContent>,
) -> ItemContent {
    ItemContent::GeneralPresentation {
        context: Some("After Communion".into()),
        source,
    }
}

fn text_slide(body: &str) -> SlideContent {
    SlideContent::Text {
        header: Some("Pahibalo".into()),
        body: body.into(),
        footer: Some("Opisina".into()),
    }
}

fn image_slide(image: Option<u16>) -> SlideContent {
    SlideContent::Image {
        image: image.map(|n| ManagedAssetId::from_entity(entity(n))),
        header: None,
        caption: Some("Pista".into()),
        description: Some("A crowd".into()),
    }
}

fn notices(slides: Vec<SlideContent>) -> PresentationContent {
    PresentationContent {
        slides: slides
            .into_iter()
            .zip(1..)
            .map(|(content, n)| PresentationSlide {
                id: slide_id(n),
                auto_play_seconds: None,
                content,
            })
            .collect(),
        ..PresentationContent::default()
    }
}

fn psalm(verses: u16, projected: bool) -> PsalmContent {
    PsalmContent {
        reference: Some("Ps 128".into()),
        refrain: Some("Bulahan".into()),
        verses: (1..=verses)
            .map(|n| PsalmVerse {
                id: verse_id(n),
                text: format!("Verse {n}").as_str().into(),
            })
            .collect(),
        projected,
    }
}

fn psalm_item(psalm: PsalmContent) -> ItemContent {
    ItemContent::Psalm {
        header: HeaderChoice::Inherit,
        psalm,
    }
}

fn gospel(projected: bool) -> ReadingContent {
    ReadingContent {
        title: Some("Ebanghelyo".into()),
        reference: Some("Lk 2:22".into()),
        text: Some("Sa pag-abot\n\nMibalik sila".into()),
        projected,
        acclamation: Some(said("Himaya kanimo")),
        exchanges: ReadingExchanges {
            opening: vec![exchange(70, Some("Ang Ginoo"), "Ug uban")],
            closing: vec![exchange(72, Some("Ang Pulong"), "Dalayegon ka")],
        },
    }
}

fn reading_item(reading: ReadingContent) -> ItemContent {
    ItemContent::Reading {
        role: None,
        own_exchanges: false,
        reading,
    }
}

fn sequence_item(cues: Vec<CueContent>) -> ItemContent {
    let cues = cues.into_iter().zip(1..).map(|(content, n)| SequenceCue {
        id: cue_id(n),
        content,
    });
    ItemContent::CustomSequence(cues.collect())
}

/// Plan 2 with these items, numbered from 100, and both default headers. Its
/// title Cue is off.
fn planned(contents: Vec<ItemContent>) -> MassPlans {
    let mut plans = plans_with_a_sunday();
    let id = plan_id(2);
    plans
        .create_empty(
            celebration_id(1),
            new_plan(2, sunday_morning()),
            "Cebuano",
            &parish(),
            source(2000),
        )
        .expect("plan");
    let mut details = plan(&plans).details().clone();
    details.response_header = Some("TUBAG".into());
    details.psalm_header = Some("SALMO".into());
    plans.edit_details(id, revision(3), details).expect("edit");
    let off = TitleCue {
        enabled: false,
        ..TitleCue::default()
    };
    plans.set_title_cue(id, revision(4), off).expect("title");
    let first = plan(&plans).sections().sections()[0].id();
    plans
        .edit_sections(id, revision(5), &latest(), |sections| {
            for (index, content) in contents.into_iter().enumerate() {
                let n = 100 + index as u16;
                let title = format!("Item {n}");
                let item = PlanItem::added(item_id(n), title.as_str().into(), content);
                sections.add_item(first, index, item.expect("item"))?;
            }
            Ok(())
        })
        .expect("items");
    plans
}

fn plan(plans: &MassPlans) -> &MassPlan {
    plans.plan(plan_id(2)).expect("plan")
}

fn cues<'a>(plans: &'a MassPlans, library: &LibraryContent<'a>) -> Vec<PlanCue<'a>> {
    plans.cues(plan_id(2), library).expect("cues")
}

/// One Cue in one line: what it does, then the private words after a bar.
fn line(cue: &PlanCue) -> String {
    let headed = |header: &Option<&str>, words: String| match header {
        Some(header) => format!("[{header}] {words}"),
        None => words,
    };
    let below = |words: String, footer: &Option<&str>| match footer {
        Some(footer) => format!("{words} ({footer})"),
        None => words,
    };
    let shown = match &cue.output {
        CueOutput::Project(shown) => match shown {
            Projected::CelebrationTitle { title, date } => format!("celebration {title} ({date})"),
            Projected::SongIdentification { title, credits } => {
                below(format!("song {title}"), credits)
            }
            Projected::Lyrics { label, text } => format!("lyrics {}", headed(label, text.body())),
            Projected::Response { header, text, .. } => {
                format!("response {}", headed(header, text.body()))
            }
            Projected::ReadingIdentification { title, reference } => {
                below(format!("reading {}", title.unwrap_or("-")), reference)
            }
            Projected::ReadingPassage { reference, text } => {
                below(format!("passage {}", text.body()), reference)
            }
            Projected::Psalm {
                header,
                reference,
                text,
            } => below(format!("psalm {}", headed(header, text.body())), reference),
            Projected::GeneralText {
                header,
                text,
                footer,
            } => below(format!("text {}", headed(header, text.body())), footer),
            Projected::GeneralImage {
                header, caption, ..
            } => below(format!("image {}", headed(header, String::new())), caption),
        },
        CueOutput::OperatorTrigger { speaker } => format!("trigger {speaker:?}"),
        CueOutput::Hold => "hold".into(),
        CueOutput::Wait => "wait".into(),
        CueOutput::Blackout => "blackout".into(),
        CueOutput::Unavailable(reason) => format!("unavailable {reason:?}"),
    };
    match cue.private {
        Some(private) => format!("{shown} | {}", private.for_operator()),
        None => shown,
    }
}

fn lines(cues: &[PlanCue]) -> Vec<String> {
    cues.iter().map(line).collect()
}

fn reasons(cues: &[PlanCue]) -> Vec<UnavailableReason> {
    let reason = |cue: &PlanCue| match cue.output {
        CueOutput::Unavailable(reason) => Some(reason),
        _ => None,
    };
    cues.iter().filter_map(reason).collect()
}

/// The lines a plan of one item gives.
fn lines_of(content: ItemContent, library: &LibraryContent) -> Vec<String> {
    let plans = planned(vec![content]);
    let library = library.clone();
    lines(&plans.cues(plan_id(2), &library).expect("cues"))
}

/// Why the Cues of a plan of one item are unavailable, and how many it gives.
fn reasons_of(content: ItemContent, library: &LibraryContent) -> (Vec<UnavailableReason>, usize) {
    let plans = planned(vec![content]);
    let library = library.clone();
    let cues = plans.cues(plan_id(2), &library).expect("cues");
    (reasons(&cues), cues.len())
}

fn parts(cues: &[PlanCue]) -> Vec<(CuePart, usize)> {
    cues.iter()
        .filter_map(|cue| match cue.place {
            CuePlace::Item { part, slide, .. } => Some((part, slide.slide)),
            CuePlace::CelebrationTitle => None,
        })
        .collect()
}

fn none() -> LibraryContent<'static> {
    LibraryContent::default()
}

#[test]
fn a_song_gives_its_identification_and_then_every_occurrence_with_its_slides() {
    let words = lyrics();
    let library = library_song(&words);
    let plans = planned(vec![library_item()]);
    let cues = cues(&plans, &library);
    assert_eq!(
        lines(&cues),
        [
            "song Dalaygon (Villanueva)",
            "lyrics [Verse] One",
            "lyrics [Verse] Two\nthree",
            "lyrics [Chorus] Alleluia",
            "lyrics [Verse] One",
            "lyrics [Verse] Two\nthree",
            "lyrics [Chorus] Alleluia",
        ]
    );
    assert_eq!(
        parts(&cues),
        [
            (CuePart::SongIdentification, 0),
            (CuePart::Occurrence(occurrence(1)), 0),
            (CuePart::Occurrence(occurrence(1)), 1),
            (CuePart::Occurrence(occurrence(2)), 0),
            (CuePart::Occurrence(occurrence(3)), 0),
            (CuePart::Occurrence(occurrence(3)), 1),
            (CuePart::Occurrence(occurrence(4)), 0),
        ]
    );
}

#[test]
fn an_identification_shows_what_was_written_for_this_mass_over_the_library() {
    let words = lyrics();
    let library = library_song(&words);
    let titled = Identification {
        title: Some("Gloria".into()),
        ..Identification::default()
    };
    let item = song(titled, ChosenSong::library(arrangement(1)));
    assert_eq!(lines_of(item, &library)[0], "song Gloria (Villanueva)");

    let hidden = Identification {
        shown: false,
        ..Identification::default()
    };
    let item = song(hidden, ChosenSong::library(arrangement(1)));
    assert_eq!(lines_of(item, &library)[0], "lyrics [Verse] One");
}

#[test]
fn a_changed_copy_is_sung_with_its_forked_section() {
    let mut own = lyrics();
    assert!(
        own.fork_occurrence(occurrence(4), section(3))
            .expect("fork")
    );
    own.set_section_lyrics(section(3), "Amen".into())
        .expect("words");
    let copy = SongCopy {
        base: revision(7000),
        lyrics: own,
    };
    let item = || {
        song(
            Identification::default(),
            ChosenSong::Library {
                arrangement: arrangement(1),
                copy: Some(copy.clone()),
            },
        )
    };
    let words = lyrics();
    let found = lines_of(item(), &library_song(&words));
    assert_eq!(found[3], "lyrics [Chorus] Alleluia");
    assert!(found[6].ends_with("Amen"), "{found:?}");

    // Only the title and credits are the Library's.
    let (reasons, count) = reasons_of(item(), &none());
    assert_eq!(reasons, [UnavailableReason::MissingFromLibrary]);
    assert_eq!(count, 7);
}

#[test]
fn a_song_written_for_this_mass_needs_no_library() {
    let titled = Identification {
        title: Some("Bag-ong awit".into()),
        ..Identification::default()
    };
    let found = lines_of(song(titled, ChosenSong::Own(lyrics())), &none());
    assert_eq!(found[0], "song Bag-ong awit");
    assert_eq!(found.len(), 7);

    let untitled = song(Identification::default(), ChosenSong::Own(lyrics()));
    let (reasons, count) = reasons_of(untitled, &none());
    assert_eq!(reasons, [UnavailableReason::Lacks(Gap::NoTitle)]);
    assert_eq!(count, 7);
}

#[test]
fn a_missing_or_unreadable_arrangement_gives_one_unavailable_cue() {
    let missing = reasons_of(library_item(), &none());
    assert_eq!(missing, (vec![UnavailableReason::MissingFromLibrary], 1));

    let unreadable = LibraryContent {
        arrangements: [(arrangement(1), Loaded::Unreadable)].into(),
        ..none()
    };
    let found = reasons_of(library_item(), &unreadable);
    assert_eq!(found, (vec![UnavailableReason::Unreadable], 1));

    // A title and credits written for this Mass can still be shown.
    let named = Identification {
        shown: true,
        title: Some("Gloria".into()),
        credits: Some("Koro".into()),
    };
    let item = song(named, ChosenSong::library(arrangement(1)));
    assert_eq!(
        lines_of(item, &none()),
        ["song Gloria (Koro)", "unavailable MissingFromLibrary"]
    );
}

#[test]
fn a_title_written_for_this_mass_does_not_hide_that_the_credits_are_missing() {
    let titled = Identification {
        title: Some("Gloria".into()),
        ..Identification::default()
    };
    let linked = song(titled.clone(), ChosenSong::library(arrangement(1)));
    let missing = UnavailableReason::MissingFromLibrary;
    assert_eq!(reasons_of(linked, &none()), (vec![missing], 1));

    let copy = SongCopy {
        base: revision(7000),
        lyrics: lyrics(),
    };
    let copied = song(
        titled,
        ChosenSong::Library {
            arrangement: arrangement(1),
            copy: Some(copy),
        },
    );
    let found = lines_of(copied, &none());
    assert_eq!(found[0], "unavailable MissingFromLibrary");
    assert_eq!(found.len(), 7);
}

#[test]
fn what_a_sequence_lacks_is_unavailable_where_it_would_be_sung() {
    let mut words = lyrics();
    words.sections[1].lyrics = " \n".into();
    let (reasons, count) = reasons_of(library_item(), &library_song(&words));
    let blank = UnavailableReason::Lacks(Gap::NoLyrics(section(2)));
    assert_eq!((reasons, count), (vec![blank, blank], 7));

    let mut words = lyrics();
    words.sections.pop();
    let (reasons, count) = reasons_of(library_item(), &library_song(&words));
    let unknown = UnavailableReason::UnknownSection(section(2));
    assert_eq!((reasons, count), (vec![unknown, unknown], 7));

    let mut words = lyrics();
    words.sequence.clear();
    let (reasons, count) = reasons_of(library_item(), &library_song(&words));
    let empty = UnavailableReason::Lacks(Gap::EmptySequence);
    assert_eq!((reasons, count), (vec![empty], 2));
}

#[test]
fn a_psalm_sings_the_refrain_before_the_first_verse_and_after_every_verse() {
    let refrain = "psalm [SALMO] Bulahan (Ps 128)";
    assert_eq!(lines_of(psalm_item(psalm(0, false)), &none()), [refrain]);
    assert_eq!(
        lines_of(psalm_item(psalm(1, false)), &none()),
        [refrain, "wait | Verse 1", refrain]
    );

    let plans = planned(vec![psalm_item(psalm(3, false))]);
    let found = cues(&plans, &none());
    assert_eq!(
        lines(&found),
        [
            refrain,
            "wait | Verse 1",
            refrain,
            "wait | Verse 2",
            refrain,
            "wait | Verse 3",
            refrain,
        ]
    );
    assert_eq!(
        parts(&found)[..4],
        [
            (CuePart::OpeningRefrain, 0),
            (CuePart::Verse(verse_id(1)), 0),
            (CuePart::RefrainAfter(verse_id(1)), 0),
            (CuePart::Verse(verse_id(2)), 0),
        ]
    );
}

#[test]
fn a_psalm_can_project_its_verses() {
    let mut content = psalm(1, true);
    content.verses[0].text = "One\n\nTwo".into();
    assert_eq!(
        lines_of(psalm_item(content), &none()),
        [
            "psalm [SALMO] Bulahan (Ps 128)",
            "passage One (Ps 128)",
            "passage Two (Ps 128)",
            "psalm [SALMO] Bulahan (Ps 128)",
        ]
    );
}

#[test]
fn what_a_psalm_lacks_is_unavailable_in_its_place() {
    let mut content = psalm(1, false);
    content.refrain = None;
    let (reasons, count) = reasons_of(psalm_item(content), &none());
    let refrain = UnavailableReason::Lacks(Gap::NoRefrain);
    assert_eq!((reasons, count), (vec![refrain, refrain], 3));

    let (reasons, count) = reasons_of(psalm_item(psalm(0, true)), &none());
    let verses = UnavailableReason::Lacks(Gap::NoVerses);
    assert_eq!((reasons, count), (vec![verses], 2));
    let plans = planned(vec![psalm_item(psalm(0, true))]);
    assert_eq!(
        parts(&cues(&plans, &none())),
        [(CuePart::OpeningRefrain, 0), (CuePart::Whole, 0)]
    );

    let mut content = psalm(2, true);
    content.verses[1].text = " ".into();
    let (reasons, count) = reasons_of(psalm_item(content), &none());
    let verse = UnavailableReason::Lacks(Gap::BlankVerse {
        verse: verse_id(2),
        position: 1,
    });
    assert_eq!((reasons, count), (vec![verse], 5));
}

#[test]
fn a_verse_that_is_private_and_blank_still_leaves_the_refrain_up() {
    let mut content = psalm(1, false);
    content.verses[0].text = " ".into();
    assert_eq!(lines_of(psalm_item(content), &none())[1], "wait");
}

#[test]
fn a_response_gives_each_prompt_and_then_its_response() {
    let exchanges = vec![
        exchange(1, Some("Ang Ginoo"), "Ug uban\n\nkanimo"),
        exchange(2, None, "Amen"),
        exchange(3, Some("Lakaw kamo"), " "),
    ];
    let content = words(HeaderChoice::Inherit, exchanges);
    let item = response_item(HeaderChoice::Inherit, EntrySource::Own(content));
    let plans = planned(vec![item]);
    let found = cues(&plans, &none());
    let blank = Gap::Response(ResponseFinding::BlankResponse(exchange_id(3)));
    assert_eq!(
        lines(&found),
        [
            "trigger Deacon | Ang Ginoo".to_owned(),
            "response [TUBAG] Ug uban".to_owned(),
            "response [TUBAG] kanimo".to_owned(),
            "response [TUBAG] Amen".to_owned(),
            "trigger Deacon | Lakaw kamo".to_owned(),
            format!("unavailable {:?}", UnavailableReason::Lacks(blank)),
        ]
    );
    assert_eq!(
        parts(&found),
        [
            (CuePart::Prompt(exchange_id(1)), 0),
            (CuePart::Response(exchange_id(1)), 0),
            (CuePart::Response(exchange_id(1)), 1),
            (CuePart::Response(exchange_id(2)), 0),
            (CuePart::Prompt(exchange_id(3)), 0),
            (CuePart::Response(exchange_id(3)), 0),
        ]
    );
}

#[test]
fn a_header_comes_from_the_item_then_the_entry_then_the_plan() {
    let own = |text: &str| HeaderChoice::Own(text.into());
    let first = |item: HeaderChoice, entry: HeaderChoice| {
        let content = words(entry, vec![exchange(1, None, "Amen")]);
        let library = LibraryContent {
            responses: [(
                (response_entry_id(900), revision(9000)),
                Loaded::Found(&content),
            )]
            .into(),
            ..none()
        };
        let source = EntrySource::Linked(response_entry_id(900));
        lines_of(response_item(item, source), &library).remove(0)
    };
    let inherit = HeaderChoice::Inherit;
    assert_eq!(first(own("A"), own("B")), "response [A] Amen");
    assert_eq!(first(inherit.clone(), own("B")), "response [B] Amen");
    assert_eq!(first(inherit.clone(), inherit), "response [TUBAG] Amen");
    assert_eq!(first(HeaderChoice::Hide, own("B")), "response Amen");
    assert_eq!(
        first(HeaderChoice::Inherit, HeaderChoice::Hide),
        "response Amen"
    );
}

#[test]
fn a_linked_entry_shows_the_bound_revision_and_a_changed_one_its_copy() {
    let bound = words(HeaderChoice::Inherit, vec![exchange(1, None, "Bound")]);
    let newer = words(HeaderChoice::Inherit, vec![exchange(1, None, "Newer")]);
    let copy = words(HeaderChoice::Inherit, vec![exchange(1, None, "Changed")]);
    let entry = response_entry_id(900);
    let mut library = LibraryContent {
        responses: [
            ((entry, revision(9000)), Loaded::Found(&bound)),
            ((entry, revision(9001)), Loaded::Found(&newer)),
        ]
        .into(),
        ..none()
    };
    let linked = || response_item(HeaderChoice::Inherit, EntrySource::Linked(entry));
    let changed = response_item(
        HeaderChoice::Inherit,
        EntrySource::Changed {
            entry,
            base: revision(9000),
            content: copy,
        },
    );
    assert_eq!(lines_of(linked(), &library), ["response [TUBAG] Bound"]);
    assert_eq!(lines_of(changed, &none()), ["response [TUBAG] Changed"]);

    // Another revision does not stand in for the bound one.
    library.responses.remove(&(entry, revision(9000)));
    let found = reasons_of(linked(), &library);
    assert_eq!(found, (vec![UnavailableReason::MissingFromLibrary], 1));
    let damaged = [((entry, revision(9000)), Loaded::Unreadable)];
    library.responses.extend(damaged);
    let found = reasons_of(linked(), &library);
    assert_eq!(found, (vec![UnavailableReason::Unreadable], 1));
}

#[test]
fn a_reading_gives_its_exchanges_around_the_title_acclamation_and_passage() {
    let plans = planned(vec![reading_item(gospel(true))]);
    let found = cues(&plans, &none());
    assert_eq!(
        lines(&found),
        [
            "trigger Deacon | Ang Ginoo",
            "response [TUBAG] Ug uban",
            "reading Ebanghelyo (Lk 2:22)",
            "response [TUBAG] Himaya kanimo",
            "passage Sa pag-abot (Lk 2:22)",
            "passage Mibalik sila (Lk 2:22)",
            "trigger Deacon | Ang Pulong",
            "response [TUBAG] Dalayegon ka",
        ]
    );
    assert_eq!(parts(&found)[5], (CuePart::Passage, 1));

    let found = lines_of(reading_item(gospel(false)), &none());
    assert_eq!(
        found[3..5],
        [
            "response [TUBAG] Himaya kanimo",
            "reading Ebanghelyo (Lk 2:22) | Sa pag-abot\n\nMibalik sila",
        ]
    );
    assert_eq!(found.len(), 7);
}

#[test]
fn a_private_passage_leaves_the_title_up() {
    let mut reading = gospel(false);
    let plans = planned(vec![reading_item(reading.clone())]);
    let found = cues(&plans, &none());
    assert_eq!(
        parts(&found)[2..5],
        [
            (CuePart::ReadingIdentification, 0),
            (CuePart::Acclamation, 0),
            (CuePart::Passage, 0),
        ]
    );

    // The title is still there when no acclamation took its place.
    reading.acclamation = None;
    let found = lines_of(reading_item(reading.clone()), &none());
    assert_eq!(
        found[2..4],
        [
            "reading Ebanghelyo (Lk 2:22)",
            "wait | Sa pag-abot\n\nMibalik sila",
        ]
    );

    reading = gospel(false);
    reading.title = None;
    reading.reference = None;
    let found = lines_of(reading_item(reading), &none());
    let untitled = format!("unavailable {:?}", UnavailableReason::Lacks(Gap::NoTitle));
    assert_eq!(found[2], untitled);
    assert_eq!(
        found[4],
        format!("{untitled} | Sa pag-abot\n\nMibalik sila")
    );
}

#[test]
fn what_a_reading_lacks_is_unavailable_in_its_place() {
    let mut reading = gospel(true);
    reading.text = None;
    let (reasons, count) = reasons_of(reading_item(reading.clone()), &none());
    let passage = UnavailableReason::Lacks(Gap::NoPassage);
    assert_eq!((reasons, count), (vec![passage], 7));

    // Nothing was to be shown, so nothing is missing from Program.
    reading.projected = false;
    let found = lines_of(reading_item(reading.clone()), &none());
    assert_eq!(found[4], "reading Ebanghelyo (Lk 2:22)");
    reading.acclamation = None;
    assert_eq!(lines_of(reading_item(reading), &none())[3], "wait");

    let mut reading = gospel(true);
    reading.title = None;
    let found = lines_of(reading_item(reading.clone()), &none());
    assert_eq!(found[2], "reading - (Lk 2:22)");
    reading.reference = None;
    let (reasons, count) = reasons_of(reading_item(reading.clone()), &none());
    let title = UnavailableReason::Lacks(Gap::NoTitle);
    assert_eq!((reasons, count), (vec![title], 8));

    reading.text = None;
    let found = lines_of(reading_item(reading), &none());
    assert_eq!(found[2], "unavailable NothingChosen");
    assert_eq!(found.len(), 6);
}

#[test]
fn a_general_presentation_gives_its_slides_with_the_private_context() {
    let content = notices(vec![
        text_slide("Bake sale"),
        image_slide(Some(40)),
        text_slide(" "),
        image_slide(None),
    ]);
    let library = LibraryContent {
        presentations: [(
            (presentation_id(950), revision(9500)),
            Loaded::Found(&content),
        )]
        .into(),
        ..none()
    };
    let item = presentation_item(EntrySource::Linked(presentation_id(950)));
    let plans = planned(vec![item]);
    let found = cues(&plans, &library);
    let shown = lines(&found);
    assert_eq!(
        shown[..2],
        [
            "text [Pahibalo] Bake sale (Opisina) | After Communion",
            "image  (Pista) | After Communion",
        ]
    );
    let lacks = |finding| UnavailableReason::Lacks(Gap::Presentation(finding));
    assert_eq!(
        reasons(&found),
        [
            lacks(PresentationFinding::BlankBody(slide_id(3))),
            lacks(PresentationFinding::NoImage(slide_id(4))),
        ]
    );
    assert_eq!(parts(&found)[3], (CuePart::Slide(slide_id(4)), 0));
}

#[test]
fn an_entry_without_content_gives_one_unavailable_cue() {
    let empty = words(HeaderChoice::Inherit, Vec::new());
    let item = response_item(HeaderChoice::Inherit, EntrySource::Own(empty));
    let gap = Gap::Response(ResponseFinding::NoExchange);
    assert_eq!(
        reasons_of(item, &none()),
        (vec![UnavailableReason::Lacks(gap)], 1)
    );

    let item = presentation_item(EntrySource::Own(notices(Vec::new())));
    let gap = Gap::Presentation(PresentationFinding::NoSlide);
    assert_eq!(
        reasons_of(item, &none()),
        (vec![UnavailableReason::Lacks(gap)], 1)
    );

    let item = presentation_item(EntrySource::Linked(presentation_id(950)));
    assert_eq!(
        lines_of(item, &none()),
        ["unavailable MissingFromLibrary | After Communion"]
    );
}

#[test]
fn a_psalm_item_can_hide_or_replace_the_header_of_its_refrain() {
    let first = |header| {
        let psalm = psalm(0, false);
        lines_of(ItemContent::Psalm { header, psalm }, &none()).remove(0)
    };
    assert_eq!(
        first(HeaderChoice::Own("Tubag".into())),
        "psalm [Tubag] Bulahan (Ps 128)"
    );
    assert_eq!(first(HeaderChoice::Hide), "psalm Bulahan (Ps 128)");
}

#[test]
fn a_hold_is_black_and_a_blackout_changes_the_state() {
    let plans = planned(vec![ItemContent::Hold, ItemContent::Blackout]);
    let found = cues(&plans, &none());
    assert_eq!(lines(&found), ["hold | Item 100", "blackout | Item 101"]);
}

fn mixed_sequence() -> Vec<CueContent> {
    vec![
        CueContent::Prompt(prompt("Tindog")),
        CueContent::Response {
            header: HeaderChoice::Inherit,
            response: said("Amen"),
        },
        CueContent::Response {
            header: HeaderChoice::Own("Koro".into()),
            response: said("Aleluya"),
        },
        CueContent::Response {
            header: HeaderChoice::Hide,
            response: said("Kyrie"),
        },
        CueContent::Slide(text_slide("Kandila")),
        CueContent::Wait {
            label: Some("Prosesyon".into()),
        },
        CueContent::Hold { label: None },
        CueContent::Blackout {
            label: Some("Kangitngit".into()),
        },
    ]
}

#[test]
fn a_custom_sequence_gives_its_own_cues() {
    assert_eq!(
        lines_of(sequence_item(mixed_sequence()), &none()),
        [
            "trigger Deacon | Tindog",
            "response [TUBAG] Amen",
            "response [Koro] Aleluya",
            "response Kyrie",
            "text [Pahibalo] Kandila (Opisina)",
            "wait | Prosesyon",
            "hold",
            "blackout | Kangitngit",
        ]
    );

    let blank = vec![
        CueContent::Slide(text_slide("")),
        CueContent::Response {
            header: HeaderChoice::Inherit,
            response: said(""),
        },
    ];
    let lacks = |n, position| {
        UnavailableReason::Lacks(Gap::BlankCue {
            cue: cue_id(n),
            position,
        })
    };
    assert_eq!(
        reasons_of(sequence_item(blank), &none()),
        (vec![lacks(1, 0), lacks(2, 1)], 2)
    );
}

#[test]
fn an_item_nothing_was_chosen_for_gives_one_unavailable_cue() {
    for content in [
        ItemContent::Song(SongContent::default()),
        reading_item(ReadingContent::default()),
        psalm_item(PsalmContent::default()),
        response_item(HeaderChoice::Inherit, EntrySource::Unset),
        presentation_item(EntrySource::Unset),
        sequence_item(Vec::new()),
    ] {
        let found = reasons_of(content, &none());
        assert_eq!(found, (vec![UnavailableReason::NothingChosen], 1));
    }
}

#[test]
fn an_item_left_out_gives_no_cue_and_an_unresolved_one_an_unavailable_cue() {
    let mut plans = plans_with_a_sunday();
    let day = details(SUNDAY, "Holy Family", None);
    plans
        .edit_celebration(celebration_id(1), revision(20), day)
        .expect("season unknown");
    from_template(&mut plans, 2, &cebuano());
    let id = plan_id(2);
    let gloria = ids(plan(&plans))[GLORIA];
    let found = |plans: &MassPlans| {
        let cues = plan(plans).item_cues(gloria, &none()).expect("cues");
        lines(&cues)
    };
    assert_eq!(found(&plans), ["unavailable Unresolved"]);

    let mut choose = |n, choice| {
        plans
            .set_override(id, revision(n), gloria, Some(choice))
            .expect("override");
        found(&plans)
    };
    assert_eq!(choose(21, Override::Include), ["unavailable NothingChosen"]);
    assert!(choose(22, Override::Omit).is_empty());
    let all = cues(&plans, &none());
    assert!(
        !all.iter()
            .any(|cue| matches!(cue.place, CuePlace::Item { item, .. } if item == gloria))
    );
}

#[test]
fn an_optional_item_nobody_filled_gives_no_cue() {
    let reading = TemplateItemKind::ReadingSlot {
        role: ReadingRole::Gospel,
        exchanges: gospel(false).exchanges,
    };
    let reading = TemplateItem::new(item_id(711), "Gospel", Requirement::Optional, reading);
    let template = template(
        700,
        "Cebuano",
        vec![
            song_slot(710, "Offertory", Requirement::Optional),
            reading.expect("item"),
            presentation(712, "Notices", 950),
        ],
    );
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &template);
    let items = ids(plan(&plans));
    let of = |plans: &MassPlans, item| {
        lines(&plan(plans).item_cues(items[item], &none()).expect("cues"))
    };
    assert!(of(&plans, 0).is_empty());
    assert!(of(&plans, 1).is_empty());
    // A linked entry was chosen, so its loss is shown.
    assert_eq!(of(&plans, 2), ["unavailable MissingFromLibrary"]);

    let mut started = gospel(false);
    started.text = None;
    plans
        .set_reading(plan_id(2), revision(30), items[1], started)
        .expect("reading");
    assert_eq!(of(&plans, 1).len(), 7);
}

#[test]
fn an_item_of_another_plan_is_refused() {
    let plans = planned(vec![ItemContent::Hold]);
    assert_eq!(
        plan(&plans).item_cues(item_id(999), &none()),
        Err(MassPlanError::UnknownItem(item_id(999)))
    );
}

#[test]
fn the_title_cue_comes_first_when_it_is_on() {
    let mut plans = planned(vec![ItemContent::Hold]);
    assert_eq!(lines(&cues(&plans, &none())), ["hold | Item 100"]);

    let mut show = |n, title: Option<&str>| {
        let cue = TitleCue {
            title: title.map(str::to_owned),
            ..TitleCue::default()
        };
        plans
            .set_title_cue(plan_id(2), revision(n), cue)
            .expect("title");
        let found = cues(&plans, &none());
        assert_eq!(found[0].place, CuePlace::CelebrationTitle);
        lines(&found)
    };
    assert_eq!(
        show(10, None),
        ["celebration Holy Family (2026-12-27)", "hold | Item 100"]
    );
    assert_eq!(show(11, Some("Pista"))[0], "celebration Pista (2026-12-27)");
}

/// One item of every kind, with private words everywhere they are allowed.
fn every_kind() -> Vec<ItemContent> {
    let mut psalm = psalm(2, false);
    psalm.verses[0].text = "secret-a".into();
    psalm.verses[1].text = "secret-b".into();
    let mut reading = gospel(false);
    reading.text = Some("secret-c".into());
    reading.exchanges.opening[0].prompt = Some(prompt("secret-d"));
    let response = words(
        HeaderChoice::Inherit,
        vec![exchange(1, Some("secret-e"), "Amen")],
    );
    vec![
        library_item(),
        reading_item(reading),
        psalm_item(psalm),
        response_item(HeaderChoice::Inherit, EntrySource::Own(response)),
        ItemContent::GeneralPresentation {
            context: Some("secret-f".into()),
            source: EntrySource::Own(notices(vec![text_slide("Bake sale")])),
        },
        ItemContent::Hold,
        ItemContent::Blackout,
        sequence_item(vec![
            CueContent::Prompt(prompt("secret-g")),
            CueContent::Slide(text_slide("Kandila")),
            CueContent::Wait {
                label: Some("secret-h".into()),
            },
            CueContent::Hold {
                label: Some("secret-i".into()),
            },
            CueContent::Blackout {
                label: Some("secret-j".into()),
            },
        ]),
    ]
}

#[test]
fn a_full_mass_gives_the_cues_of_its_items_one_after_another() {
    let mut plans = planned(every_kind());
    plans
        .set_title_cue(plan_id(2), revision(10), TitleCue::default())
        .expect("title");
    let words = lyrics();
    let library = library_song(&words);
    let refrain = "psalm [SALMO] Bulahan (Ps 128)";
    let all = cues(&plans, &library);
    assert_eq!(
        lines(&all),
        [
            "celebration Holy Family (2026-12-27)",
            "song Dalaygon (Villanueva)",
            "lyrics [Verse] One",
            "lyrics [Verse] Two\nthree",
            "lyrics [Chorus] Alleluia",
            "lyrics [Verse] One",
            "lyrics [Verse] Two\nthree",
            "lyrics [Chorus] Alleluia",
            "trigger Deacon | secret-d",
            "response [TUBAG] Ug uban",
            "reading Ebanghelyo (Lk 2:22)",
            "response [TUBAG] Himaya kanimo",
            "reading Ebanghelyo (Lk 2:22) | secret-c",
            "trigger Deacon | Ang Pulong",
            "response [TUBAG] Dalayegon ka",
            refrain,
            "wait | secret-a",
            refrain,
            "wait | secret-b",
            refrain,
            "trigger Deacon | secret-e",
            "response [TUBAG] Amen",
            "text [Pahibalo] Bake sale (Opisina) | secret-f",
            "hold | Item 105",
            "blackout | Item 106",
            "trigger Deacon | secret-g",
            "text [Pahibalo] Kandila (Opisina)",
            "wait | secret-h",
            "hold | secret-i",
            "blackout | secret-j",
        ]
    );
    let places: BTreeSet<CuePlace> = all.iter().map(|cue| cue.place).collect();
    assert_eq!(places.len(), all.len());

    let one_by_one: Vec<PlanCue> = ids(plan(&plans))
        .into_iter()
        .flat_map(|item| plan(&plans).item_cues(item, &library).expect("cues"))
        .collect();
    assert_eq!(one_by_one, all[1..]);
}

#[test]
fn no_private_words_are_in_what_is_projected() {
    let plans = planned(every_kind());
    let words = lyrics();
    let library = library_song(&words);
    let mut private = 0;
    for cue in cues(&plans, &library) {
        private += usize::from(cue.private.is_some());
        if let CueOutput::Project(shown) = &cue.output {
            let shown = format!("{shown:?}");
            assert!(!shown.contains("secret"), "{shown}");
            assert!(!shown.contains("Item 1"), "{shown}");
        }
    }
    assert_eq!(private, 13);
}

#[test]
fn a_place_stays_when_other_parts_move() {
    let own = |lyrics| {
        let titled = Identification {
            title: Some("Awit".into()),
            ..Identification::default()
        };
        song(titled, ChosenSong::Own(lyrics))
    };
    let mut moved = lyrics();
    assert!(
        moved
            .move_occurrence(occurrence(3), Step::Up)
            .expect("move")
    );
    let mut verses = psalm(3, false);
    let before = planned(vec![own(lyrics()), psalm_item(verses.clone())]);
    verses.verses.reverse();
    let mut after = planned(vec![own(moved), psalm_item(verses)]);
    let first = plan(&after).sections().sections()[0].id();
    after
        .edit_sections(plan_id(2), revision(10), &latest(), |sections| {
            sections.move_item(item_id(101), first, 0)
        })
        .expect("move");

    let (before, after) = (cues(&before, &none()), cues(&after, &none()));
    assert_ne!(lines(&before), lines(&after));
    assert_eq!(before.len(), after.len());
    for cue in &before {
        let same = after.iter().find(|other| other.place == cue.place);
        assert_eq!(same, Some(cue));
    }
}

#[test]
fn a_projected_text_keeps_its_lines_as_typed_for_pagination() {
    let words = lyrics();
    let library = library_song(&words);
    let plans = planned(vec![library_item()]);
    let found = cues(&plans, &library);
    let CueOutput::Project(Projected::Lyrics { text, .. }) = &found[2].output else {
        panic!("lyrics");
    };
    assert_eq!(text.authored(), "Two \nthree");
    assert_eq!(text.body(), "Two\nthree");
    let CuePlace::Item { slide, .. } = found[2].place else {
        panic!("an item");
    };
    assert_eq!(slide, SlidePosition { slide: 1, piece: 0 });
}
