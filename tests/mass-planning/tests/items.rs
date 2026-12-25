//! T3.9a acceptance tests for what each kind of Mass item holds.

mod common;

use common::*;
use domain::identity::{
    ExchangeId, GeneralPresentationId, ManagedAssetId, MassItemId, OccurrenceId,
    PresentationSlideId, PsalmVerseId, ResponseEntryId, SectionId, SequenceCueId,
};
use domain::mass_planning::{
    ChosenSong, CueContent, EntryRevisions, EntrySource, Finding, Gap, HeaderChoice,
    Identification, ItemContent, LocalContent, MassPlan, MassPlanError, MassPlans, MassTemplate,
    NotCopied, OnLocalContent, Outcome, Override, PlanField, PlanItem, PlanItemParts, PsalmContent,
    PsalmVerse, ReadingContent, ReadingExchanges, ReadingRole, Requirement, Season, SequenceCue,
    ShownArrangement, SongContent, SongCopy, TemplateItem, TemplateItemError, TemplateItemKind,
};
use domain::private_text::PrivateText;
use domain::reusable_content::{
    Exchange, LiturgicalRole, PresentationContent, PresentationFinding, PresentationSlide, Prompt,
    PromptSpeaker, Response, ResponseContent, ResponseFinding, ResponseSpeaker,
    ReusableContentError, SlideContent,
};
use domain::song_library::{
    ArrangementLyrics, OccurrenceDraft, SectionDraft, SongLibraryError, Step,
};

fn exchange_id(n: u16) -> ExchangeId {
    ExchangeId::from_entity(entity(n))
}

fn section(n: u16) -> SectionId {
    SectionId::from_entity(entity(n))
}

fn occurrence(n: u16) -> OccurrenceId {
    OccurrenceId::from_entity(entity(n))
}

fn response_id(n: u16) -> ResponseEntryId {
    ResponseEntryId::from_entity(entity(n))
}

fn said(text: &str) -> Response {
    Response {
        speaker: ResponseSpeaker::All,
        text: text.into(),
    }
}

fn prompt(text: &str) -> Prompt {
    Prompt {
        speaker: PromptSpeaker::Lector,
        text: text.into(),
    }
}

fn exchange(n: u16, called: &str, answer: &str) -> Exchange {
    Exchange {
        id: exchange_id(n),
        prompt: Some(prompt(called)),
        response: said(answer),
    }
}

fn gospel_exchanges() -> ReadingExchanges {
    ReadingExchanges {
        opening: vec![
            exchange(
                70,
                "Ang Ginoo maga-uban kaninyo",
                "Ug uban sa imong espiritu",
            ),
            exchange(
                71,
                "Pagbasa sa Santos nga Ebanghelyo",
                "Himaya kanimo, Ginoo",
            ),
        ],
        closing: vec![exchange(72, "Ang Pulong sa Ginoo", "Dalayegon ka")],
    }
}

fn gospel() -> ReadingContent {
    ReadingContent {
        title: Some("Pagbasa sa Santos nga Ebanghelyo".into()),
        reference: Some("Lk 2:22-40".into()),
        text: Some("Sa pag-abot sa panahon".into()),
        projected: false,
        acclamation: Some(said("Aleluya")),
        exchanges: gospel_exchanges(),
    }
}

fn psalm() -> PsalmContent {
    PsalmContent {
        reference: Some("Ps 128".into()),
        refrain: Some("Bulahan ang mahadlokon sa Ginoo".into()),
        verses: vec![verse(90, "Bulahan ka"), verse(91, "Ang imong asawa")],
        projected: false,
    }
}

fn verse_id(n: u16) -> PsalmVerseId {
    PsalmVerseId::from_entity(entity(n))
}

fn verse(n: u16, text: &str) -> PsalmVerse {
    PsalmVerse {
        id: verse_id(n),
        text: text.into(),
    }
}

fn cue_id(n: u16) -> SequenceCueId {
    SequenceCueId::from_entity(entity(n))
}

fn cue(n: u16, content: CueContent) -> SequenceCue {
    SequenceCue {
        id: cue_id(n),
        content,
    }
}

/// One verse, sung twice around a chorus.
fn lyrics() -> ArrangementLyrics {
    ArrangementLyrics {
        sections: vec![
            SectionDraft::labeled(section(1), "Verse", "One\n\nTwo"),
            SectionDraft::labeled(section(2), "Chorus", "Alleluia"),
        ],
        sequence: vec![
            OccurrenceDraft::new(occurrence(1), section(1)),
            OccurrenceDraft::new(occurrence(2), section(2)),
            OccurrenceDraft::new(occurrence(3), section(1)),
        ],
    }
}

fn song_copy() -> SongCopy {
    SongCopy {
        base: revision(7000),
        lyrics: lyrics(),
    }
}

/// Arrangement `n` as [`song_copy`] starts from it.
fn shown(n: u16) -> ShownArrangement {
    ShownArrangement {
        arrangement: arrangement(n),
        revision: revision(7000),
        lyrics: lyrics(),
    }
}

fn words(text: &str) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Other,
        language: "Cebuano".into(),
        header: HeaderChoice::Inherit,
        exchanges: vec![Exchange {
            id: exchange_id(80),
            prompt: None,
            response: said(text),
        }],
    }
}

fn notice(body: &str) -> PresentationContent {
    PresentationContent {
        slides: vec![PresentationSlide {
            id: PresentationSlideId::from_entity(entity(81)),
            auto_play_seconds: None,
            content: text_slide(body),
        }],
        ..PresentationContent::default()
    }
}

fn text_slide(body: &str) -> SlideContent {
    SlideContent::Text {
        header: None,
        body: body.into(),
        footer: None,
    }
}

fn cues() -> Vec<SequenceCue> {
    vec![
        cue(95, CueContent::Prompt(prompt("Tindog ang tanan"))),
        cue(
            96,
            CueContent::Response {
                header: HeaderChoice::Own("Tubag".into()),
                response: said("Amen"),
            },
        ),
        cue(
            97,
            CueContent::Slide(text_slide("Pagpanalangin sa kandila")),
        ),
        cue(
            98,
            CueContent::Wait {
                label: Some("Procession".into()),
            },
        ),
        cue(99, CueContent::Hold { label: None }),
        cue(100, CueContent::Blackout { label: None }),
    ]
}

const SONG: usize = 0;
const READING: usize = 1;
const PSALM_ITEM: usize = 2;
const RESPONSE: usize = 3;
const NOTICE: usize = 4;
const HOLD: usize = 5;
const BLACKOUT: usize = 6;
const SEQUENCE: usize = 7;

/// One added item of each kind, nothing filled in yet.
fn empty_items() -> Vec<PlanItem> {
    [
        ("Communion", ItemContent::Song(SongContent::default())),
        (
            "Announcement reading",
            ItemContent::Reading {
                role: None,
                own_exchanges: false,
                reading: ReadingContent::default(),
            },
        ),
        (
            "Psalm",
            ItemContent::Psalm {
                header: HeaderChoice::Inherit,
                psalm: PsalmContent::default(),
            },
        ),
        (
            "Blessing",
            ItemContent::Response {
                header: HeaderChoice::Inherit,
                chosen: false,
                source: EntrySource::Unset,
            },
        ),
        (
            "Notices",
            ItemContent::GeneralPresentation {
                context: None,
                source: EntrySource::Unset,
            },
        ),
        ("Homily", ItemContent::Hold),
        ("Lights out", ItemContent::Blackout),
        ("Candle rite", ItemContent::CustomSequence(Vec::new())),
    ]
    .into_iter()
    .enumerate()
    .map(|(n, (title, content))| {
        PlanItem::added(item_id(100 + n as u16), title.into(), content).expect("item")
    })
    .collect()
}

/// Plan 2, made without a template, with one item of each kind.
fn planned() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    plans
        .create_empty(
            celebration_id(1),
            new_plan(2, sunday_morning()),
            "Cebuano",
            &parish(),
            source(2000),
        )
        .expect("plan");
    let first = plan(&plans, 2).sections().sections()[0].id();
    plans
        .edit_sections(plan_id(2), revision(3), &latest(), |sections| {
            for (index, item) in empty_items().into_iter().enumerate() {
                sections.add_item(first, index, item)?;
            }
            Ok(())
        })
        .expect("items");
    plans
}

fn plan(plans: &MassPlans, n: u16) -> &MassPlan {
    plans.plan(plan_id(n)).expect("plan")
}

fn at(plans: &MassPlans, position: usize) -> MassItemId {
    ids(plan(plans, 2))[position]
}

fn content(plans: &MassPlans, n: u16, position: usize) -> ItemContent {
    items(plan(plans, n))[position].content().clone()
}

fn song(plans: &MassPlans, position: usize) -> SongContent {
    let ItemContent::Song(song) = content(plans, 2, position) else {
        panic!("a Song");
    };
    song
}

/// [`planned`] with every item given content.
fn filled() -> MassPlans {
    let mut plans = planned();
    let item = ids(plan(&plans, 2));
    let id = plan_id(2);
    plans
        .choose_arrangement(
            id,
            revision(10),
            item[SONG],
            Some(arrangement(1)),
            OnLocalContent::Refuse,
        )
        .expect("song");
    plans
        .customize_song(id, revision(11), item[SONG], shown(1))
        .expect("copy");
    let identification = Identification {
        shown: false,
        title: Some("Dalaygon".into()),
        credits: Some("Choir".into()),
    };
    plans
        .set_identification(id, revision(12), item[SONG], identification)
        .expect("identification");
    plans
        .set_reading(id, revision(13), item[READING], gospel())
        .expect("reading");
    plans
        .set_psalm(id, revision(14), item[PSALM_ITEM], psalm())
        .expect("psalm");
    plans
        .link_entry(
            id,
            revision(15),
            item[RESPONSE],
            response_entry(900),
            OnLocalContent::Refuse,
            &latest(),
        )
        .expect("response");
    plans
        .set_own_content(
            id,
            revision(16),
            item[NOTICE],
            LocalContent::Presentation(notice("Bake sale")),
        )
        .expect("notice");
    plans
        .set_delivery_context(
            id,
            revision(17),
            item[NOTICE],
            Some("After Communion".into()),
        )
        .expect("context");
    plans
        .set_item_title(id, revision(18), item[HOLD], "Homily, Fr. Ramon".into())
        .expect("title");
    plans
        .set_sequence(id, revision(19), item[SEQUENCE], cues())
        .expect("sequence");
    plans
}

#[test]
fn each_kind_of_item_starts_empty_and_holds_its_own_content() {
    let plans = planned();
    for (found, added) in items(plan(&plans, 2)).into_iter().zip(empty_items()) {
        assert_eq!(found, &added);
    }
    assert!(song(&plans, SONG).identification.shown);

    let plans = filled();
    assert_eq!(
        content(&plans, 2, SONG),
        ItemContent::Song(SongContent {
            moment: None,
            identification: Identification {
                shown: false,
                title: Some("Dalaygon".into()),
                credits: Some("Choir".into()),
            },
            song: Some(ChosenSong::Library {
                arrangement: arrangement(1),
                copy: Some(song_copy()),
            }),
        })
    );
    assert_eq!(
        content(&plans, 2, READING),
        ItemContent::Reading {
            role: None,
            own_exchanges: true,
            reading: gospel(),
        }
    );
    assert_eq!(
        content(&plans, 2, PSALM_ITEM),
        ItemContent::Psalm {
            header: HeaderChoice::Inherit,
            psalm: psalm(),
        }
    );
    assert_eq!(
        content(&plans, 2, RESPONSE),
        ItemContent::Response {
            header: HeaderChoice::Inherit,
            chosen: true,
            source: EntrySource::Linked(response_id(900)),
        }
    );
    assert_eq!(
        content(&plans, 2, NOTICE),
        ItemContent::GeneralPresentation {
            context: Some("After Communion".into()),
            source: EntrySource::Own(notice("Bake sale")),
        }
    );
    assert_eq!(
        content(&plans, 2, SEQUENCE),
        ItemContent::CustomSequence(cues())
    );
    let hold = items(plan(&plans, 2))[HOLD];
    assert_eq!(hold.title().for_operator(), "Homily, Fr. Ramon");
    assert_eq!(
        items(plan(&plans, 2))[SONG].arrangement(),
        Some(arrangement(1))
    );
}

#[test]
fn an_item_takes_only_the_content_of_its_own_kind() {
    let mut plans = planned();
    let item = ids(plan(&plans, 2));
    let before = plans.clone();
    let id = plan_id(2);
    let next = revision(10);
    let refused = |position: usize| Err(MassPlanError::ContentNotAllowed(item[position]));
    assert_eq!(
        plans.choose_arrangement(id, next, item[HOLD], None, OnLocalContent::Refuse),
        refused(HOLD)
    );
    assert_eq!(
        plans.customize_song(id, next, item[READING], shown(1)),
        refused(READING)
    );
    assert_eq!(
        plans.set_own_lyrics(id, next, item[SEQUENCE], lyrics()),
        refused(SEQUENCE)
    );
    assert_eq!(
        plans.set_identification(id, next, item[PSALM_ITEM], Identification::default()),
        refused(PSALM_ITEM)
    );
    assert_eq!(
        plans.set_reading(id, next, item[PSALM_ITEM], gospel()),
        refused(PSALM_ITEM)
    );
    assert_eq!(
        plans.set_psalm(id, next, item[READING], psalm()),
        refused(READING)
    );
    assert_eq!(
        plans.set_sequence(id, next, item[BLACKOUT], cues()),
        refused(BLACKOUT)
    );
    assert_eq!(
        plans.set_delivery_context(id, next, item[RESPONSE], None),
        refused(RESPONSE)
    );
    for (position, entry) in [
        (RESPONSE, presentation_entry(950)),
        (NOTICE, response_entry(900)),
        (SONG, response_entry(900)),
    ] {
        assert_eq!(
            plans.link_entry(
                id,
                next,
                item[position],
                entry,
                OnLocalContent::Discard,
                &latest()
            ),
            refused(position)
        );
    }
    for (position, own) in [
        (RESPONSE, LocalContent::Presentation(notice("x"))),
        (NOTICE, LocalContent::Response(words("x"))),
        (SEQUENCE, LocalContent::Response(words("x"))),
    ] {
        assert_eq!(
            plans.set_own_content(id, next, item[position], own),
            refused(position)
        );
    }
    assert_eq!(
        plans.set_item_title(id, next, item[HOLD], " ".into()),
        Err(MassPlanError::BlankField(PlanField::ItemTitle))
    );
    assert_eq!(plans, before);
}

#[test]
fn an_item_that_stays_never_changes_its_kind() {
    let mut plans = planned();
    let hold = at(&plans, HOLD);
    let blackout = PlanItem::added(hold, "Homily".into(), ItemContent::Blackout).expect("item");
    let before = plans.clone();
    assert_eq!(
        plans.edit_sections(plan_id(2), revision(10), &latest(), |sections| {
            sections.replace_item(blackout)
        }),
        Err(MassPlanError::KindChanged(hold))
    );
    assert_eq!(plans, before);
}

#[test]
fn a_song_copy_keeps_the_arrangement_and_the_revision_it_came_from() {
    let mut plans = planned();
    let item = at(&plans, SONG);
    let id = plan_id(2);
    assert_eq!(
        plans.customize_song(id, revision(10), item, shown(1)),
        Err(MassPlanError::NoArrangement(item))
    );
    plans
        .choose_arrangement(
            id,
            revision(10),
            item,
            Some(arrangement(1)),
            OnLocalContent::Refuse,
        )
        .expect("song");
    assert_eq!(
        plans.edit_song_copy(id, revision(11), item, lyrics()),
        Err(MassPlanError::NotChanged(item))
    );
    // The dialog was opened on another Arrangement.
    let before = plans.clone();
    assert_eq!(
        plans.customize_song(id, revision(11), item, shown(2)),
        Err(MassPlanError::StaleContent(item))
    );
    assert_eq!(plans, before);
    plans
        .customize_song(id, revision(11), item, shown(1))
        .expect("copy");
    assert_eq!(
        plans.customize_song(id, revision(12), item, shown(1)),
        Err(MassPlanError::ChangedForThisMass(item))
    );
    let mut changed = lyrics();
    changed
        .set_section_lyrics(section(1), "One\nTwo".into())
        .expect("lyrics");
    plans
        .edit_song_copy(id, revision(12), item, changed.clone())
        .expect("edit");
    assert_eq!(
        song(&plans, SONG).song,
        Some(ChosenSong::Library {
            arrangement: arrangement(1),
            copy: Some(SongCopy {
                base: revision(7000),
                lyrics: changed,
            }),
        })
    );
}

#[test]
fn a_song_copy_follows_the_arrangements_own_rules() {
    let mut plans = filled();
    let item = at(&plans, SONG);
    let before = plans.clone();
    let mut attempt = |change: &dyn Fn(&mut ArrangementLyrics)| {
        let mut lyrics = lyrics();
        change(&mut lyrics);
        plans.edit_song_copy(plan_id(2), revision(30), item, lyrics)
    };
    assert_eq!(
        attempt(&|lyrics| lyrics.sections[1].id = section(1)),
        Err(MassPlanError::SongLyrics(
            SongLibraryError::DuplicateSection(section(1))
        ))
    );
    assert_eq!(
        attempt(&|lyrics| lyrics.sequence[1].id = occurrence(1)),
        Err(MassPlanError::SongLyrics(
            SongLibraryError::DuplicateOccurrence(occurrence(1))
        ))
    );
    assert_eq!(
        attempt(&|lyrics| lyrics.sequence[1].section = section(9)),
        Err(MassPlanError::SongLyrics(
            SongLibraryError::SectionNotInArrangement {
                arrangement: arrangement(1),
                section: section(9),
            }
        ))
    );
    assert_eq!(plans, before);
}

#[test]
fn another_arrangement_or_the_librarys_version_needs_the_copy_to_be_given_up() {
    let mut plans = filled();
    let item = at(&plans, SONG);
    let id = plan_id(2);
    let before = plans.clone();
    for chosen in [Some(arrangement(2)), Some(arrangement(1)), None] {
        assert_eq!(
            plans.choose_arrangement(id, revision(30), item, chosen, OnLocalContent::Refuse),
            Err(MassPlanError::ChangedForThisMass(item))
        );
    }
    assert_eq!(plans, before);

    // The Library's version of the same Arrangement keeps the identification.
    plans
        .choose_arrangement(
            id,
            revision(30),
            item,
            Some(arrangement(1)),
            OnLocalContent::Discard,
        )
        .expect("return");
    let returned = song(&plans, SONG);
    assert_eq!(returned.song, Some(ChosenSong::library(arrangement(1))));
    assert_eq!(returned.identification.title.as_deref(), Some("Dalaygon"));

    // Another Song is not presented under the title and credits of this one.
    let mut plans = before;
    plans
        .choose_arrangement(
            id,
            revision(30),
            item,
            Some(arrangement(2)),
            OnLocalContent::Discard,
        )
        .expect("another");
    assert_eq!(
        song(&plans, SONG),
        SongContent {
            moment: None,
            identification: Identification {
                shown: false,
                title: None,
                credits: None,
            },
            song: Some(ChosenSong::library(arrangement(2))),
        }
    );
}

#[test]
fn editing_one_occurrence_only_leaves_the_others_linked() {
    let mut lyrics = lyrics();
    assert_eq!(lyrics.fork_occurrence(occurrence(3), section(5)), Ok(true));
    let placed: Vec<_> = lyrics.sequence.iter().map(|o| (o.id, o.section)).collect();
    assert_eq!(
        placed,
        [
            (occurrence(1), section(1)),
            (occurrence(2), section(2)),
            (occurrence(3), section(5)),
        ]
    );
    // The new section starts as the shared one and sits right after it.
    assert_eq!(
        lyrics.sections[1],
        SectionDraft::labeled(section(5), "Verse", "One\n\nTwo")
    );
    lyrics
        .set_section_lyrics(section(5), "Last time".into())
        .expect("lyrics");
    assert_eq!(lyrics.sections[0].lyrics, "One\n\nTwo");

    let before = lyrics.clone();
    assert_eq!(lyrics.fork_occurrence(occurrence(3), section(6)), Ok(false));
    assert_eq!(
        lyrics.fork_occurrence(occurrence(9), section(6)),
        Err(SongLibraryError::UnknownOccurrence(occurrence(9)))
    );
    lyrics
        .repeat_occurrence(occurrence(4), occurrence(3))
        .expect("repeat");
    assert_eq!(
        lyrics.fork_occurrence(occurrence(4), section(1)),
        Err(SongLibraryError::DuplicateSection(section(1)))
    );
    assert_eq!(lyrics.sections, before.sections);

    // Moving and removing occurrences never touches a section.
    lyrics
        .move_occurrence(occurrence(4), Step::Up)
        .expect("move");
    lyrics.remove_occurrence(occurrence(4)).expect("remove");
    lyrics.remove_occurrence(occurrence(3)).expect("remove");
    assert_eq!(lyrics.sections, before.sections);
}

#[test]
fn a_blank_optional_text_is_absent() {
    let mut plans = planned();
    let item = ids(plan(&plans, 2));
    let id = plan_id(2);
    let blank = || Some(" \n".to_owned());
    plans
        .set_identification(
            id,
            revision(10),
            item[SONG],
            Identification {
                shown: true,
                title: blank(),
                credits: blank(),
            },
        )
        .expect("identification");
    plans
        .set_reading(
            id,
            revision(11),
            item[READING],
            ReadingContent {
                title: blank(),
                reference: blank(),
                text: Some("  ".into()),
                acclamation: Some(said(" ")),
                ..ReadingContent::default()
            },
        )
        .expect("reading");
    plans
        .set_psalm(
            id,
            revision(12),
            item[PSALM_ITEM],
            PsalmContent {
                reference: blank(),
                refrain: blank(),
                ..PsalmContent::default()
            },
        )
        .expect("psalm");
    plans
        .set_delivery_context(id, revision(13), item[NOTICE], Some(" ".into()))
        .expect("context");
    plans
        .set_sequence(
            id,
            revision(14),
            item[SEQUENCE],
            vec![cue(
                95,
                CueContent::Wait {
                    label: Some(" ".into()),
                },
            )],
        )
        .expect("sequence");
    for (position, empty) in empty_items().iter().enumerate().take(SEQUENCE) {
        assert_eq!(&content(&plans, 2, position), empty.content());
    }
    assert_eq!(
        content(&plans, 2, SEQUENCE),
        ItemContent::CustomSequence(vec![cue(95, CueContent::Wait { label: None })])
    );
}

#[test]
fn a_passage_and_verses_are_given_for_projection_only_when_the_operator_chose_it() {
    let mut reading = gospel();
    assert_eq!(reading.projected_passage(), None);
    reading.projected = true;
    assert_eq!(reading.projected_passage(), Some("Sa pag-abot sa panahon"));
    let mut psalm = psalm();
    assert_eq!(psalm.projected_verses().count(), 0);
    psalm.projected = true;
    let verses: Vec<_> = psalm.projected_verses().collect();
    assert_eq!(verses, ["Bulahan ka", "Ang imong asawa"]);
}

#[test]
fn a_readings_exchanges_follow_the_rules_of_a_library_entry() {
    let mut plans = planned();
    let item = at(&plans, READING);
    let before = plans.clone();
    let mut attempt = |exchanges| {
        let reading = ReadingContent {
            exchanges,
            ..ReadingContent::default()
        };
        plans.set_reading(plan_id(2), revision(10), item, reading)
    };
    // One identity names one exchange of the whole Reading.
    let twice = ReadingExchanges {
        opening: vec![exchange(70, "a", "b")],
        closing: vec![exchange(70, "c", "d")],
    };
    assert_eq!(
        attempt(twice),
        Err(MassPlanError::Content(
            ReusableContentError::DuplicateExchange(exchange_id(70))
        ))
    );
    let blank = ReadingExchanges {
        opening: Vec::new(),
        closing: vec![exchange(71, " ", "d")],
    };
    assert_eq!(
        attempt(blank),
        Err(MassPlanError::Content(ReusableContentError::BlankPrompt(
            exchange_id(71)
        )))
    );
    assert_eq!(plans, before);
}

#[test]
fn a_custom_sequence_takes_text_slides_and_no_blank_header() {
    let mut plans = planned();
    let item = at(&plans, SEQUENCE);
    let before = plans.clone();
    let image = CueContent::Slide(SlideContent::Image {
        image: Some(ManagedAssetId::from_entity(entity(5))),
        header: None,
        caption: None,
        description: None,
    });
    assert_eq!(
        plans.set_sequence(plan_id(2), revision(10), item, vec![cue(95, image)]),
        Err(MassPlanError::ContentNotAllowed(item))
    );
    let header = CueContent::Response {
        header: HeaderChoice::Own(" ".into()),
        response: said("Amen"),
    };
    assert_eq!(
        plans.set_sequence(plan_id(2), revision(10), item, vec![cue(95, header)]),
        Err(MassPlanError::BlankField(PlanField::HeaderText))
    );
    assert_eq!(plans, before);
}

#[test]
fn replacing_the_linked_entry_drops_the_copy_and_binds_the_new_one() {
    let mut plans = filled();
    let item = at(&plans, RESPONSE);
    let id = plan_id(2);
    plans
        .customize(
            id,
            revision(30),
            item,
            revision(9000),
            LocalContent::Response(words("Mine")),
        )
        .expect("customize");
    assert_eq!(plan(&plans, 2).bindings(), &EntryRevisions::new());

    let before = plans.clone();
    let link = |plans: &mut MassPlans, entry, local| {
        let entry = response_entry(entry);
        plans.link_entry(id, revision(31), item, entry, local, &latest())
    };
    // The copy goes only when the operator says so, also for its own entry.
    for entry in [900, 901] {
        assert_eq!(
            link(&mut plans, entry, OnLocalContent::Refuse),
            Err(MassPlanError::ChangedForThisMass(item))
        );
    }
    assert!(matches!(
        link(&mut plans, 903, OnLocalContent::Discard),
        Err(MassPlanError::UnknownEntry { .. })
    ));
    assert_eq!(plans, before);

    link(&mut plans, 901, OnLocalContent::Discard).expect("replace");
    let found = items(plan(&plans, 2))[RESPONSE];
    assert_eq!(found.linked_entry(), Some(response_entry(901)));
    assert_eq!(found.local(), None);
    assert_eq!(
        plan(&plans, 2).bindings(),
        &EntryRevisions::from([(response_entry(901), revision(9010))])
    );
}

#[test]
fn content_for_this_mass_only_needs_no_entry_and_keeps_an_entrys_rules() {
    let mut plans = filled();
    let notices = at(&plans, NOTICE);
    let response = at(&plans, RESPONSE);
    let id = plan_id(2);
    let before = plans.clone();
    // A linked item is changed through its copy instead.
    assert_eq!(
        plans.set_own_content(
            id,
            revision(30),
            response,
            LocalContent::Response(words("x"))
        ),
        Err(MassPlanError::LinksEntry(response))
    );
    let mut silent = notice("x");
    silent.auto_play_seconds = 0;
    assert_eq!(
        plans.set_own_content(
            id,
            revision(30),
            notices,
            LocalContent::Presentation(silent)
        ),
        Err(MassPlanError::Content(ReusableContentError::ZeroAutoPlay))
    );
    assert_eq!(
        plans.edit_local(
            id,
            revision(30),
            notices,
            LocalContent::Presentation(notice("x"))
        ),
        Err(MassPlanError::NoLibraryEntry(notices))
    );
    assert_eq!(plans, before);

    let found = items(plan(&plans, 2))[NOTICE];
    assert_eq!(found.linked_entry(), None);
    assert_eq!(found.local(), None);
    plans
        .set_own_content(
            id,
            revision(30),
            notices,
            LocalContent::Presentation(notice("Moved to Friday")),
        )
        .expect("edit");
    // The delivery context stays whatever the source is.
    let context = |plans: &MassPlans| match content(plans, 2, NOTICE) {
        ItemContent::GeneralPresentation { context, .. } => context,
        other => panic!("not a General Presentation: {other:?}"),
    };
    let kept = Some(PrivateText::from("After Communion"));
    assert_eq!(context(&plans), kept);
    let link = |plans: &mut MassPlans, local| {
        let entry = presentation_entry(950);
        plans.link_entry(id, revision(31), notices, entry, local, &latest())
    };
    assert_eq!(
        link(&mut plans, OnLocalContent::Refuse),
        Err(MassPlanError::ChangedForThisMass(notices))
    );
    link(&mut plans, OnLocalContent::Discard).expect("link");
    assert_eq!(context(&plans), kept);
}

#[test]
fn a_response_of_its_own_shows_its_own_header() {
    let mut plans = planned();
    let item = at(&plans, RESPONSE);
    let id = plan_id(2);
    let header = |plans: &MassPlans| {
        plan(plans, 2)
            .header_for(item, None)
            .expect("header")
            .map(str::to_owned)
    };
    assert_eq!(header(&plans), None);
    let mut own = words("Amen");
    own.header = HeaderChoice::Own("Pag-ampo".into());
    plans
        .set_own_content(id, revision(10), item, LocalContent::Response(own))
        .expect("own");
    assert_eq!(header(&plans).as_deref(), Some("Pag-ampo"));
    plans
        .set_header_choice(id, revision(11), item, HeaderChoice::Hide)
        .expect("hide");
    assert_eq!(header(&plans), None);
}

fn slot(role: ReadingRole, exchanges: ReadingExchanges) -> Result<TemplateItem, TemplateItemError> {
    TemplateItem::new(
        item_id(513),
        "Reading",
        Requirement::Required,
        TemplateItemKind::ReadingSlot { role, exchanges },
    )
}

#[test]
fn a_new_plan_copies_the_exchanges_of_its_templates_reading_slots() {
    let gospel = slot(ReadingRole::Gospel, gospel_exchanges()).expect("slot");
    let psalm = slot(ReadingRole::ResponsorialPsalm, ReadingExchanges::default())
        .expect("a Psalm slot without exchanges");
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &template(500, "Cebuano", vec![gospel]));
    from_template(&mut plans, 3, &template(501, "Cebuano", vec![psalm]));
    assert_eq!(
        content(&plans, 2, 0),
        ItemContent::Reading {
            role: Some(ReadingRole::Gospel),
            own_exchanges: false,
            reading: ReadingContent {
                exchanges: gospel_exchanges(),
                ..ReadingContent::default()
            },
        }
    );
    assert_eq!(
        content(&plans, 3, 0),
        ItemContent::Psalm {
            header: HeaderChoice::Inherit,
            psalm: PsalmContent::default(),
        }
    );
}

#[test]
fn a_template_slots_exchanges_are_checked_and_a_psalm_slot_takes_none() {
    let blank = ReadingExchanges {
        opening: vec![exchange(70, " ", "a")],
        closing: Vec::new(),
    };
    assert_eq!(
        slot(ReadingRole::Gospel, blank),
        Err(TemplateItemError::Exchanges(
            ReusableContentError::BlankPrompt(exchange_id(70))
        ))
    );
    let twice = ReadingExchanges {
        opening: vec![exchange(70, "a", "a")],
        closing: vec![exchange(70, "b", "b")],
    };
    assert_eq!(
        slot(ReadingRole::FirstReading, twice),
        Err(TemplateItemError::Exchanges(
            ReusableContentError::DuplicateExchange(exchange_id(70))
        ))
    );
    assert_eq!(
        slot(ReadingRole::ResponsorialPsalm, gospel_exchanges()),
        Err(TemplateItemError::PsalmExchanges)
    );
}

#[test]
fn a_stored_reading_cannot_have_the_role_of_the_psalm() {
    let content = ItemContent::Reading {
        role: Some(ReadingRole::ResponsorialPsalm),
        own_exchanges: false,
        reading: ReadingContent::default(),
    };
    assert_eq!(
        PlanItem::added(item_id(1), "Psalm".into(), content).map(|_| ()),
        Err(MassPlanError::ContentNotAllowed(item_id(1)))
    );
}

#[test]
fn duplicate_and_reuse_copy_every_kind_of_content() {
    let mut plans = filled();
    plans
        .duplicate(plan_id(2), new_plan(3, sunday_morning()), source(3000))
        .expect("duplicate");
    plans
        .create_celebration(
            celebration_id(5),
            revision(5),
            details("2027-01-03", "Later", Some(Season::Christmas)),
        )
        .expect("celebration");
    plans
        .reuse(
            plan_id(2),
            celebration_id(5),
            new_plan(4, schedule("2027-01-03", "09:00", false)),
            source(4000),
        )
        .expect("reuse");
    for n in [3, 4] {
        for (copied, kept) in items(plan(&plans, n)).iter().zip(items(plan(&plans, 2))) {
            assert_ne!(copied.id(), kept.id());
            assert_eq!(copied.title(), kept.title());
            assert_eq!(copied.content(), kept.content());
        }
        assert_eq!(items(plan(&plans, n)).len(), 8);
    }
    let marked = |n| -> Vec<usize> {
        let marks = items(plan(&plans, n)).into_iter().enumerate();
        marks
            .filter_map(|(position, item)| item.needs_review().then_some(position))
            .collect()
    };
    assert_eq!(marked(3), []);
    // The response shows the Library as it is, and the others show no words.
    let written = [SONG, READING, PSALM_ITEM, NOTICE, SEQUENCE];
    assert_eq!(marked(4), written);

    // Changing a Psalm reviews it, as it does a Reading.
    let item = ids(plan(&plans, 4));
    let mut verses = psalm();
    verses.verses.pop();
    plans
        .set_psalm(plan_id(4), revision(40), item[PSALM_ITEM], verses)
        .expect("psalm");
    assert_eq!(plan(&plans, 4).readings_needing_review(), [item[READING]]);
}

/// Plan 4, reused from [`filled`]: its Reading and Psalm are marked for review.
fn carried_over() -> MassPlans {
    let mut plans = filled();
    plans
        .create_celebration(
            celebration_id(5),
            revision(5),
            details("2027-01-03", "Later", Some(Season::Christmas)),
        )
        .expect("celebration");
    reuse(&mut plans, 2, 4, 5, "2027-01-03");
    plans
}

/// Whether the Reading of plan 4 is still marked after it became `reading`.
fn marked_after_reading(plans: &mut MassPlans, reading: &ReadingContent) -> bool {
    let item = ids(plan(plans, 4))[READING];
    // Each change needs a revision the plan is not on.
    let spare = [revision(41), revision(42)];
    let next = spare
        .into_iter()
        .find(|id| *id != plan(plans, 4).revision());
    plans
        .set_reading(plan_id(4), next.expect("spare"), item, reading.clone())
        .expect("reading");
    plan(plans, 4).readings_needing_review().contains(&item)
}

/// The same for its Psalm.
fn marked_after_psalm(plans: &mut MassPlans, psalm: &PsalmContent) -> bool {
    let item = ids(plan(plans, 4))[PSALM_ITEM];
    plans
        .set_psalm(plan_id(4), revision(42), item, psalm.clone())
        .expect("psalm");
    plan(plans, 4).readings_needing_review().contains(&item)
}

#[test]
fn showing_and_reordering_a_reading_keeps_its_review_mark() {
    let mut plans = carried_over();
    let mut reading = gospel();
    reading.projected = true;
    assert!(marked_after_reading(&mut plans, &reading), "projected");
    reading.exchanges.opening.reverse();
    assert!(marked_after_reading(&mut plans, &reading), "moved");
    reading.exchanges.closing[0].response.speaker = ResponseSpeaker::Choir;
    assert!(marked_after_reading(&mut plans, &reading), "speaker");
    reading.exchanges.closing.push(Exchange {
        id: exchange_id(73),
        prompt: None,
        response: said(""),
    });
    assert!(marked_after_reading(&mut plans, &reading), "empty added");
    reading.exchanges.closing.pop();
    assert!(marked_after_reading(&mut plans, &reading), "empty removed");
}

#[test]
fn changed_words_clear_the_review_mark_of_a_reading() {
    let changes: [fn(&mut ReadingContent); 6] = [
        |reading| reading.title = Some("Another".into()),
        |reading| reading.reference = None,
        |reading| reading.text = Some("Another passage".into()),
        |reading| reading.acclamation = None,
        |reading| reading.exchanges.opening[0].prompt = Some(prompt("Another")),
        |reading| {
            reading.exchanges.closing.pop();
        },
    ];
    for (n, change) in changes.into_iter().enumerate() {
        let mut reading = gospel();
        change(&mut reading);
        assert!(!marked_after_reading(&mut carried_over(), &reading), "{n}");
    }
}

#[test]
fn only_changed_words_clear_the_review_mark_of_a_psalm() {
    let mut plans = carried_over();
    let mut kept = psalm();
    kept.projected = true;
    kept.verses.reverse();
    kept.verses.push(verse(92, ""));
    assert!(marked_after_psalm(&mut plans, &kept));

    let changes: [fn(&mut PsalmContent); 4] = [
        |psalm| psalm.reference = Some("Ps 1".into()),
        |psalm| psalm.refrain = None,
        |psalm| psalm.verses[0].text = "Another".into(),
        |psalm| {
            psalm.verses.pop();
        },
    ];
    for (n, change) in changes.into_iter().enumerate() {
        let mut changed = psalm();
        change(&mut changed);
        assert!(!marked_after_psalm(&mut carried_over(), &changed), "{n}");
    }
}

/// An item with this content, titled by the operator or by its template.
fn titled(n: usize, own_title: bool, content: ItemContent) -> PlanItem {
    let item = PlanItem::added(item_id(100 + n as u16), "Item".into(), content.clone());
    PlanItem::restore(PlanItemParts {
        own_title,
        content,
        ..item.expect("item").parts().clone()
    })
    .expect("item")
}

/// Plan 2 with these items, and plan 4 reused from it for Celebration 5 in the
/// same season.
fn reused(contents: Vec<(bool, ItemContent)>) -> MassPlans {
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &template(500, "Cebuano", vec![]));
    let first = plan(&plans, 2).sections().sections()[0].id();
    plans
        .edit_sections(plan_id(2), revision(3), &latest(), |sections| {
            for (index, (own_title, content)) in contents.into_iter().enumerate() {
                sections.add_item(first, index, titled(index, own_title, content))?;
            }
            Ok(())
        })
        .expect("items");
    for (n, day) in [(5, "2027-01-03"), (6, "2027-01-10")] {
        plans
            .create_celebration(
                celebration_id(n),
                revision(n),
                details(day, "Later", Some(Season::Christmas)),
            )
            .expect("celebration");
    }
    reuse(&mut plans, 2, 4, 5, "2027-01-03");
    plans
}

fn reuse(plans: &mut MassPlans, from: u16, to: u16, celebration: u16, day: &str) {
    plans
        .reuse(
            plan_id(from),
            celebration_id(celebration),
            new_plan(to, schedule(day, "09:00", false)),
            source(to * 1000),
        )
        .expect("reuse");
}

fn review_marks(plans: &MassPlans, n: u16) -> Vec<bool> {
    let items = items(plan(plans, n));
    items.iter().map(|item| item.needs_review()).collect()
}

fn song_item(
    moment: bool,
    song: Option<ChosenSong>,
    identification: Identification,
) -> ItemContent {
    ItemContent::Song(SongContent {
        moment: moment.then(|| "Communion".into()),
        identification,
        song,
    })
}

fn response_item(
    header: HeaderChoice,
    chosen: bool,
    source: EntrySource<ResponseEntryId, ResponseContent>,
) -> ItemContent {
    ItemContent::Response {
        header,
        chosen,
        source,
    }
}

fn presentation_item(
    context: Option<&str>,
    source: EntrySource<GeneralPresentationId, PresentationContent>,
) -> ItemContent {
    ItemContent::GeneralPresentation {
        context: context.map(Into::into),
        source,
    }
}

fn notices_entry() -> GeneralPresentationId {
    GeneralPresentationId::from_entity(entity(950))
}

fn library_response(chosen: bool) -> ItemContent {
    let linked = EntrySource::Linked(response_id(900));
    response_item(HeaderChoice::Inherit, chosen, linked)
}

#[test]
fn reuse_marks_every_kind_of_text_written_or_changed_for_one_mass() {
    let library = || Some(ChosenSong::library(arrangement(1)));
    let plain = Identification::default;
    let copy = ChosenSong::Library {
        arrangement: arrangement(1),
        copy: Some(song_copy()),
    };
    let title = Identification {
        title: Some("Dalaygon".into()),
        ..plain()
    };
    let credits = Identification {
        credits: Some("Choir".into()),
        ..plain()
    };
    let changed_words = EntrySource::Changed {
        entry: response_id(900),
        base: revision(9000),
        content: words("Amen"),
    };
    let changed_notice = EntrySource::Changed {
        entry: notices_entry(),
        base: revision(9500),
        content: notice("Bake sale"),
    };
    let own_header = HeaderChoice::Own("Tubag".into());
    let linked = EntrySource::Linked(response_id(900));
    let own_exchanges = ItemContent::Reading {
        role: Some(ReadingRole::Gospel),
        own_exchanges: true,
        reading: ReadingContent {
            exchanges: gospel_exchanges(),
            ..ReadingContent::default()
        },
    };
    let written = vec![
        song_item(true, Some(copy), plain()),
        song_item(true, Some(ChosenSong::Own(lyrics())), plain()),
        song_item(true, library(), title),
        song_item(true, library(), credits),
        own_exchanges,
        response_item(HeaderChoice::Inherit, false, changed_words),
        response_item(
            HeaderChoice::Inherit,
            false,
            EntrySource::Own(words("Amen")),
        ),
        response_item(own_header, false, linked),
        presentation_item(None, changed_notice),
        presentation_item(None, EntrySource::Own(notice("Bake sale"))),
        ItemContent::CustomSequence(cues()),
        ItemContent::CustomSequence(vec![cue(95, CueContent::Slide(text_slide("Kandila")))]),
        ItemContent::CustomSequence(vec![cue(
            96,
            CueContent::Response {
                header: HeaderChoice::Inherit,
                response: said("Amen"),
            },
        )]),
    ];
    let count = written.len();
    let mut plans = reused(
        written
            .into_iter()
            .map(|content| (false, content))
            .collect(),
    );
    assert_eq!(review_marks(&plans, 4), vec![true; count]);
    assert_eq!(review_marks(&plans, 2), vec![false; count]);

    plans
        .duplicate(plan_id(2), new_plan(3, sunday_morning()), source(3000))
        .expect("duplicate");
    assert_eq!(review_marks(&plans, 3), vec![false; count]);
}

#[test]
fn reuse_leaves_what_only_shows_the_library_unmarked() {
    let hidden = Identification {
        shown: false,
        ..Identification::default()
    };
    let library = || Some(ChosenSong::library(arrangement(1)));
    let linked = EntrySource::Linked(response_id(900));
    let unchanged = vec![
        song_item(true, library(), Identification::default()),
        song_item(true, library(), hidden),
        song_item(false, library(), Identification::default()),
        song_item(true, None, Identification::default()),
        library_response(false),
        library_response(true),
        response_item(HeaderChoice::Hide, false, linked),
        presentation_item(None, EntrySource::Linked(notices_entry())),
        ItemContent::Hold,
    ];
    let count = unchanged.len();
    let plans = reused(
        unchanged
            .into_iter()
            .map(|content| (false, content))
            .collect(),
    );
    assert_eq!(review_marks(&plans, 4), vec![false; count]);
}

#[test]
fn reuse_leaves_an_item_unmarked_when_its_own_words_are_only_for_the_operator() {
    let library = || Some(ChosenSong::library(arrangement(1)));
    let plain = Identification::default;
    let label = || Some("Procession".into());
    let private_cues = vec![
        cue(95, CueContent::Prompt(prompt("Tindog ang tanan"))),
        cue(96, CueContent::Wait { label: label() }),
        cue(97, CueContent::Hold { label: label() }),
        cue(98, CueContent::Blackout { label: label() }),
    ];
    let private = vec![
        ItemContent::Hold,
        ItemContent::Blackout,
        ItemContent::CustomSequence(Vec::new()),
        ItemContent::CustomSequence(private_cues),
        presentation_item(
            Some("After Communion"),
            EntrySource::Linked(notices_entry()),
        ),
        // The title of an item is private, whoever gave it.
        song_item(true, library(), plain()),
        song_item(false, library(), plain()),
        song_item(false, None, plain()),
        library_response(false),
        library_response(true),
    ];
    let count = private.len();
    let plans = reused(private.into_iter().map(|content| (true, content)).collect());
    assert_eq!(review_marks(&plans, 4), vec![false; count]);
}

#[test]
fn a_mark_for_text_of_one_mass_is_cleared_by_review_and_set_again_by_the_next_reuse() {
    let mut plans = reused(vec![
        (false, ItemContent::CustomSequence(cues())),
        (false, library_response(false)),
    ]);
    let item = ids(plan(&plans, 4));
    plans
        .clear_review(plan_id(4), revision(40), item[0])
        .expect("review");
    assert_eq!(review_marks(&plans, 4), [false, false]);

    plans
        .duplicate(
            plan_id(4),
            new_plan(7, schedule("2027-01-03", "10:00", false)),
            source(7000),
        )
        .expect("duplicate");
    assert_eq!(review_marks(&plans, 7), [false, false]);
    reuse(&mut plans, 4, 8, 6, "2027-01-10");
    assert_eq!(review_marks(&plans, 8), [true, false]);
}

/// A template with one of every slot the source can go to.
fn english_template() -> MassTemplate {
    let gospel = TemplateItemKind::ReadingSlot {
        role: ReadingRole::Gospel,
        exchanges: english_exchanges(),
    };
    let hold = TemplateItem::new(
        item_id(617),
        "Homily",
        Requirement::Always,
        TemplateItemKind::Hold,
    );
    template(
        600,
        "English",
        vec![
            song_slot(610, "Entrance", Requirement::Required),
            TemplateItem::new(item_id(613), "Gospel", Requirement::Required, gospel)
                .expect("gospel"),
            reading_slot(614, "Psalm", ReadingRole::ResponsorialPsalm),
            presentation(615, "Notices", 950),
            hold.expect("hold"),
        ],
    )
}

fn english_exchanges() -> ReadingExchanges {
    ReadingExchanges {
        opening: vec![exchange(75, "The Lord be with you", "And with your spirit")],
        closing: Vec::new(),
    }
}

#[test]
fn a_duplicate_in_another_language_lists_all_content_that_stays_behind() {
    let mut plans = plans_with_a_sunday();
    let gospel_slot = slot(ReadingRole::Gospel, gospel_exchanges()).expect("slot");
    from_template(
        &mut plans,
        2,
        &template(
            500,
            "Cebuano",
            vec![
                song_slot(510, "Entrance", Requirement::Required),
                gospel_slot,
                reading_slot(514, "Psalm", ReadingRole::ResponsorialPsalm),
                presentation(515, "Notices", 950),
            ],
        ),
    );
    let first = plan(&plans, 2).sections().sections()[0].id();
    let id = plan_id(2);
    plans
        .edit_sections(id, revision(3), &latest(), |sections| {
            for (index, item) in empty_items().into_iter().enumerate().skip(RESPONSE) {
                sections.add_item(first, index + 1, item)?;
            }
            Ok(())
        })
        .expect("items");
    let item = ids(plan(&plans, 2));
    plans
        .choose_arrangement(
            id,
            revision(4),
            item[0],
            Some(arrangement(1)),
            OnLocalContent::Refuse,
        )
        .expect("song");
    plans
        .customize_song(id, revision(5), item[0], shown(1))
        .expect("copy");
    plans
        .set_reading(id, revision(6), item[1], gospel())
        .expect("reading");
    plans
        .set_psalm(id, revision(7), item[2], psalm())
        .expect("psalm");
    plans
        .set_delivery_context(id, revision(8), item[3], Some("Slowly".into()))
        .expect("context");
    let own = LocalContent::Response(words("Amen"));
    plans
        .set_own_content(id, revision(9), item[4], own)
        .expect("own");

    let derivation = plans
        .derive(
            id,
            &english_template(),
            |_, _| true,
            &latest(),
            source(3000),
        )
        .expect("derivation");
    let summary = derivation.summary();
    assert_eq!(
        summary.not_copied,
        [
            NotCopied::Overrides(item[0]),
            NotCopied::Reading(item[1]),
            NotCopied::Reading(item[2]),
            NotCopied::Overrides(item[3]),
            NotCopied::Item(item[4]),
            NotCopied::Item(item[5]),
            NotCopied::Item(item[6]),
            NotCopied::Item(item[7]),
            NotCopied::Item(item[8]),
        ]
    );
    plans
        .create_derived(&derivation, new_plan(3, sunday_morning()))
        .expect("plan");
    // The Song crosses without its copy, and the Reading takes the template's
    // exchanges.
    assert_eq!(
        content(&plans, 3, 0),
        ItemContent::Song(SongContent {
            moment: Some("Entrance".into()),
            identification: Identification::default(),
            song: Some(ChosenSong::library(arrangement(1))),
        })
    );
    assert_eq!(
        content(&plans, 3, 1),
        ItemContent::Reading {
            role: Some(ReadingRole::Gospel),
            own_exchanges: false,
            reading: ReadingContent {
                exchanges: english_exchanges(),
                ..ReadingContent::default()
            },
        }
    );
}

fn blank_verse(n: u16, position: usize) -> Gap {
    Gap::BlankVerse {
        verse: verse_id(n),
        position,
    }
}

fn blank_cue(n: u16, position: usize) -> Gap {
    Gap::BlankCue {
        cue: cue_id(n),
        position,
    }
}

#[test]
fn content_that_is_not_complete_is_a_finding_and_never_a_refusal() {
    let mut plans = planned();
    let item = ids(plan(&plans, 2));
    let id = plan_id(2);
    let empty = |position: usize| Finding::EmptySlot(item[position]);
    assert_eq!(
        plans.findings(id),
        Ok(vec![
            empty(SONG),
            empty(READING),
            empty(PSALM_ITEM),
            empty(RESPONSE),
            empty(NOTICE),
            empty(SEQUENCE),
        ])
    );

    let gap = |position: usize, gap| Finding::Incomplete {
        item: item[position],
        gap,
    };
    plans
        .choose_arrangement(
            id,
            revision(10),
            item[SONG],
            Some(arrangement(1)),
            OnLocalContent::Refuse,
        )
        .expect("song");
    let silent = ShownArrangement {
        lyrics: ArrangementLyrics {
            sequence: Vec::new(),
            ..lyrics()
        },
        ..shown(1)
    };
    plans
        .customize_song(id, revision(11), item[SONG], silent)
        .expect("copy");
    let mut reading = ReadingContent {
        reference: Some("Lk 2".into()),
        projected: true,
        ..ReadingContent::default()
    };
    reading
        .exchanges
        .closing
        .push(exchange(70, "The word", " "));
    plans
        .set_reading(id, revision(12), item[READING], reading)
        .expect("reading");
    plans
        .set_psalm(
            id,
            revision(13),
            item[PSALM_ITEM],
            PsalmContent {
                verses: vec![verse(90, "One"), verse(91, " ")],
                ..PsalmContent::default()
            },
        )
        .expect("psalm");
    plans
        .set_own_content(
            id,
            revision(14),
            item[RESPONSE],
            LocalContent::Response(words("")),
        )
        .expect("response");
    plans
        .set_own_content(
            id,
            revision(15),
            item[NOTICE],
            LocalContent::Presentation(PresentationContent::default()),
        )
        .expect("notice");
    plans
        .set_sequence(
            id,
            revision(16),
            item[SEQUENCE],
            vec![
                cue(95, CueContent::Prompt(prompt(" "))),
                cue(96, CueContent::Slide(text_slide("Text"))),
                cue(97, CueContent::Slide(text_slide(" "))),
                cue(
                    98,
                    CueContent::Response {
                        header: HeaderChoice::Inherit,
                        response: said(""),
                    },
                ),
                cue(99, CueContent::Wait { label: None }),
            ],
        )
        .expect("sequence");
    assert_eq!(
        plans.findings(id),
        Ok(vec![
            gap(SONG, Gap::EmptySequence),
            gap(READING, Gap::NoPassage),
            gap(
                READING,
                Gap::Response(ResponseFinding::BlankResponse(exchange_id(70)))
            ),
            gap(PSALM_ITEM, Gap::NoRefrain),
            gap(PSALM_ITEM, blank_verse(91, 1)),
            gap(
                RESPONSE,
                Gap::Response(ResponseFinding::BlankResponse(exchange_id(80)))
            ),
            gap(NOTICE, Gap::Presentation(PresentationFinding::NoSlide)),
            gap(SEQUENCE, blank_cue(95, 0)),
            gap(SEQUENCE, blank_cue(97, 2)),
            gap(SEQUENCE, blank_cue(98, 3)),
        ])
    );
    plans
        .set_override(id, revision(17), item[SEQUENCE], Some(Override::Omit))
        .expect("omit");
    assert_eq!(
        items(plan(&plans, 2))[SEQUENCE].inclusion().effective(),
        Outcome::Omitted
    );
    let findings = plans.findings(id).expect("findings");
    assert!(!findings.contains(&gap(SEQUENCE, blank_cue(95, 0))));
}

/// The gaps of one item, in order.
fn gaps(plans: &MassPlans, position: usize) -> Vec<Gap> {
    let id = at(plans, position);
    let findings = plans.findings(plan_id(2)).expect("findings");
    findings
        .into_iter()
        .filter_map(|finding| match finding {
            Finding::Incomplete { item, gap } if item == id => Some(gap),
            _ => None,
        })
        .collect()
}

fn is_empty_slot(plans: &MassPlans, position: usize) -> bool {
    let found = plans.findings(plan_id(2)).expect("findings");
    found.contains(&Finding::EmptySlot(at(plans, position)))
}

#[test]
fn a_started_reading_needs_a_text_and_a_title_or_reference() {
    let reading = |title: bool, reference: bool, text: bool| ReadingContent {
        title: title.then(|| "The holy Gospel".into()),
        reference: reference.then(|| "Lk 2".into()),
        text: text.then(|| "In those days".into()),
        ..ReadingContent::default()
    };
    for (written, expected) in [
        (reading(false, true, false), vec![Gap::NoPassage]),
        (reading(true, false, false), vec![Gap::NoPassage]),
        (reading(false, false, true), vec![Gap::NoTitle]),
        (reading(true, false, true), vec![]),
        (reading(false, true, true), vec![]),
        (ReadingContent::default(), vec![]),
    ] {
        let mut plans = planned();
        let item = at(&plans, READING);
        let untouched = written == ReadingContent::default();
        plans
            .set_reading(plan_id(2), revision(10), item, written)
            .expect("reading");
        assert_eq!(gaps(&plans, READING), expected);
        assert_eq!(is_empty_slot(&plans, READING), untouched);
    }
}

#[test]
fn a_reading_or_psalm_can_be_started_and_still_be_an_empty_slot() {
    let mut plans = planned();
    let item = ids(plan(&plans, 2));
    let id = plan_id(2);
    let sung = ReadingContent {
        acclamation: Some(said("Aleluya")),
        ..ReadingContent::default()
    };
    plans
        .set_reading(id, revision(10), item[READING], sung)
        .expect("reading");
    let projected = PsalmContent {
        projected: true,
        ..PsalmContent::default()
    };
    plans
        .set_psalm(id, revision(11), item[PSALM_ITEM], projected)
        .expect("psalm");
    assert!(is_empty_slot(&plans, READING));
    assert!(is_empty_slot(&plans, PSALM_ITEM));
    assert_eq!(gaps(&plans, READING), [Gap::NoTitle, Gap::NoPassage]);
    assert_eq!(gaps(&plans, PSALM_ITEM), [Gap::NoVerses]);

    // What was started stays behind in another language.
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &cebuano());
    let item = ids(plan(&plans, 2));
    let sung = ReadingContent {
        acclamation: Some(said("Aleluya")),
        ..ReadingContent::default()
    };
    plans
        .set_reading(id, revision(10), item[GOSPEL], sung)
        .expect("reading");
    let projected = PsalmContent {
        projected: true,
        ..PsalmContent::default()
    };
    plans
        .set_psalm(id, revision(11), item[PSALM], projected)
        .expect("psalm");
    assert_eq!(
        left_behind(&plans, &english()),
        [
            NotCopied::Reading(item[PSALM]),
            NotCopied::Reading(item[GOSPEL]),
        ]
    );
}

#[test]
fn a_projected_psalm_needs_verses() {
    let mut plans = planned();
    let item = at(&plans, PSALM_ITEM);
    let mut written = PsalmContent {
        verses: Vec::new(),
        ..psalm()
    };
    plans
        .set_psalm(plan_id(2), revision(10), item, written.clone())
        .expect("psalm");
    assert_eq!(gaps(&plans, PSALM_ITEM), []);
    written.projected = true;
    plans
        .set_psalm(plan_id(2), revision(11), item, written)
        .expect("psalm");
    assert_eq!(gaps(&plans, PSALM_ITEM), [Gap::NoVerses]);
}

#[test]
fn a_blank_section_of_a_song_copy_is_a_gap_once_when_the_sequence_uses_it() {
    let mut plans = filled();
    let item = at(&plans, SONG);
    let mut blank = lyrics();
    blank.sections[0].lyrics = " \n ".into();
    blank
        .sections
        .push(SectionDraft::labeled(section(3), "Unused", ""));
    plans
        .edit_song_copy(plan_id(2), revision(30), item, blank)
        .expect("edit");
    assert_eq!(gaps(&plans, SONG), [Gap::NoLyrics(section(1))]);
}

#[test]
fn a_song_can_be_written_for_this_mass_only() {
    let mut plans = planned();
    let item = at(&plans, SONG);
    let id = plan_id(2);
    plans
        .set_own_lyrics(id, revision(10), item, lyrics())
        .expect("own");
    assert_eq!(song(&plans, SONG).song, Some(ChosenSong::Own(lyrics())));
    assert_eq!(items(plan(&plans, 2))[SONG].arrangement(), None);
    assert!(!is_empty_slot(&plans, SONG));
    assert_eq!(gaps(&plans, SONG), [Gap::NoTitle]);

    let title = Identification {
        title: Some("Dalaygon".into()),
        ..Identification::default()
    };
    plans
        .set_identification(id, revision(11), item, title)
        .expect("title");
    assert_eq!(gaps(&plans, SONG), []);
    let mut blank = lyrics();
    blank.sections[1].lyrics.clear();
    plans
        .set_own_lyrics(id, revision(12), item, blank)
        .expect("replace");
    assert_eq!(gaps(&plans, SONG), [Gap::NoLyrics(section(2))]);
    let nothing = ArrangementLyrics {
        sections: Vec::new(),
        sequence: Vec::new(),
    };
    plans
        .set_own_lyrics(id, revision(13), item, nothing)
        .expect("nothing yet");
    assert_eq!(gaps(&plans, SONG), [Gap::EmptySequence]);
}

#[test]
fn own_lyrics_follow_an_arrangements_rules_and_are_no_copy() {
    let mut plans = planned();
    let item = at(&plans, SONG);
    let id = plan_id(2);
    plans
        .set_own_lyrics(id, revision(10), item, lyrics())
        .expect("own");
    let before = plans.clone();
    let mut unknown = lyrics();
    unknown.sequence[0].section = section(9);
    assert_eq!(
        plans.set_own_lyrics(id, revision(11), item, unknown),
        Err(MassPlanError::SongLyrics(SongLibraryError::UnknownSection(
            section(9)
        )))
    );
    let mut twice = lyrics();
    twice.sections[1].id = section(1);
    assert_eq!(
        plans.set_own_lyrics(id, revision(11), item, twice),
        Err(MassPlanError::SongLyrics(
            SongLibraryError::DuplicateSection(section(1))
        ))
    );
    assert_eq!(
        plans.customize_song(id, revision(11), item, shown(1)),
        Err(MassPlanError::NoArrangement(item))
    );
    assert_eq!(
        plans.edit_song_copy(id, revision(11), item, lyrics()),
        Err(MassPlanError::NotChanged(item))
    );
    assert_eq!(plans, before);
}

#[test]
fn own_lyrics_and_an_arrangement_replace_each_other_only_on_purpose() {
    let mut plans = planned();
    let item = at(&plans, SONG);
    let id = plan_id(2);
    let choose = |plans: &mut MassPlans, n, chosen, local| {
        plans.choose_arrangement(id, revision(n), item, chosen, local)
    };
    choose(&mut plans, 10, Some(arrangement(1)), OnLocalContent::Refuse).expect("song");
    assert_eq!(
        plans.set_own_lyrics(id, revision(11), item, lyrics()),
        Err(MassPlanError::LinksEntry(item))
    );
    choose(&mut plans, 11, None, OnLocalContent::Refuse).expect("none");
    plans
        .set_own_lyrics(id, revision(12), item, lyrics())
        .expect("own");
    let title = Identification {
        title: Some("Dalaygon".into()),
        ..Identification::default()
    };
    plans
        .set_identification(id, revision(13), item, title)
        .expect("title");
    let before = plans.clone();
    for chosen in [Some(arrangement(1)), None] {
        let mut plans = before.clone();
        assert_eq!(
            choose(&mut plans, 14, chosen, OnLocalContent::Refuse),
            Err(MassPlanError::ChangedForThisMass(item))
        );
        assert_eq!(plans, before);
        choose(&mut plans, 14, chosen, OnLocalContent::Discard).expect("discard");
        // The title was that of the Song that is gone.
        assert_eq!(
            song(&plans, SONG),
            SongContent {
                song: chosen.map(ChosenSong::library),
                ..SongContent::default()
            }
        );
    }
}

#[test]
fn a_blank_moment_is_refused_as_in_a_template() {
    let blank = ItemContent::Song(SongContent {
        moment: Some(" ".into()),
        ..SongContent::default()
    });
    assert_eq!(
        PlanItem::added(item_id(1), "Song".into(), blank),
        Err(MassPlanError::BlankField(PlanField::Moment))
    );
}

#[test]
fn verses_and_cues_keep_their_identities_and_none_is_used_twice() {
    let mut plans = filled();
    let item = ids(plan(&plans, 2));
    let id = plan_id(2);
    let mut moved = psalm();
    moved.verses.reverse();
    moved.verses[0].text = " ".into();
    plans
        .set_psalm(id, revision(30), item[PSALM_ITEM], moved)
        .expect("move");
    assert_eq!(gaps(&plans, PSALM_ITEM), [blank_verse(91, 0)]);
    let mut turned = cues();
    turned.rotate_left(1);
    plans
        .set_sequence(id, revision(31), item[SEQUENCE], turned.clone())
        .expect("move");
    assert_eq!(
        content(&plans, 2, SEQUENCE),
        ItemContent::CustomSequence(turned)
    );

    let before = plans.clone();
    let mut twice = psalm();
    twice.verses[1].id = verse_id(90);
    assert_eq!(
        plans.set_psalm(id, revision(32), item[PSALM_ITEM], twice),
        Err(MassPlanError::DuplicateVerse(verse_id(90)))
    );
    let mut twice = cues();
    twice[3].id = cue_id(95);
    assert_eq!(
        plans.set_sequence(id, revision(32), item[SEQUENCE], twice),
        Err(MassPlanError::DuplicateCue(cue_id(95)))
    );
    assert_eq!(plans, before);
}

/// `old` with parts changed by `change`.
fn altered(old: &PlanItem, change: impl FnOnce(&mut PlanItemParts)) -> PlanItem {
    let mut parts = old.parts().clone();
    change(&mut parts);
    PlanItem::restore(parts).expect("item")
}

#[test]
fn a_section_edit_changes_neither_the_title_nor_the_content_of_an_item_that_stays() {
    let mut plans = plans_with_a_sunday();
    let gospel_slot = slot(ReadingRole::Gospel, gospel_exchanges()).expect("slot");
    let items_of = vec![
        song_slot(510, "Entrance", Requirement::Required),
        gospel_slot,
        response(514, "Kyrie", 900),
        presentation(515, "Notices", 950),
    ];
    from_template(&mut plans, 2, &template(500, "Cebuano", items_of));
    let id = plan_id(2);
    let item = ids(plan(&plans, 2));
    plans
        .set_own_lyrics(id, revision(3), item[0], lyrics())
        .expect("own");
    let notices = LocalContent::Presentation(notice("Mine"));
    plans
        .customize(id, revision(4), item[3], revision(9500), notices)
        .expect("customize");
    let found: Vec<PlanItem> = items(plan(&plans, 2)).into_iter().cloned().collect();
    let song_with = |change: &dyn Fn(&mut SongContent)| {
        altered(&found[0], |parts| {
            let ItemContent::Song(song) = &mut parts.content else {
                panic!("a Song");
            };
            change(song);
        })
    };
    let reading_with = |new_role, marked| {
        altered(&found[1], |parts| {
            let ItemContent::Reading {
                role,
                own_exchanges,
                ..
            } = &mut parts.content
            else {
                panic!("a Reading");
            };
            *role = new_role;
            *own_exchanges = marked;
        })
    };
    let response_with = |chosen, source| {
        altered(&found[2], |parts| {
            parts.content = ItemContent::Response {
                header: HeaderChoice::Inherit,
                chosen,
                source,
            };
        })
    };
    let linked = || EntrySource::Linked(response_id(900));
    let copied = EntrySource::Changed {
        entry: response_id(900),
        base: revision(9000),
        content: words("Mine"),
    };
    let before = plans.clone();
    for changed in [
        song_with(&|song| song.moment = Some("Offertory".into())),
        song_with(&|song| song.moment = None),
        song_with(&|song| song.song = None),
        song_with(&|song| {
            song.song = Some(ChosenSong::Library {
                arrangement: arrangement(1),
                copy: Some(song_copy()),
            });
        }),
        reading_with(Some(ReadingRole::FirstReading), false),
        reading_with(Some(ReadingRole::Gospel), true),
        response_with(true, linked()),
        response_with(false, copied),
        altered(&found[3], |parts| {
            parts.content = ItemContent::GeneralPresentation {
                context: None,
                source: EntrySource::Unset,
            };
        }),
        altered(&found[3], |parts| parts.title = "Other".into()),
        altered(&found[3], |parts| parts.own_title = true),
    ] {
        let id = changed.id();
        assert_eq!(
            plans.edit_sections(plan_id(2), revision(10), &latest(), |sections| {
                sections.replace_item(changed)
            }),
            Err(MassPlanError::ContentChanged(id))
        );
        assert_eq!(plans, before);
    }
}

/// What a Duplicate of plan 2 with `template` leaves behind.
fn left_behind(plans: &MassPlans, template: &MassTemplate) -> Vec<NotCopied> {
    plans
        .derive(plan_id(2), template, |_, _| true, &latest(), source(3000))
        .expect("derivation")
        .summary()
        .not_copied
        .clone()
}

/// One template item of every kind. The two languages differ in the entry of
/// their response and in what is said around the Gospel.
fn every_template_item(start: u16, entry: u16, exchanges: ReadingExchanges) -> Vec<TemplateItem> {
    let of = |n: u16, title: &str, requirement, kind| {
        TemplateItem::new(item_id(start + n), title, requirement, kind).expect("item")
    };
    let gospel = TemplateItemKind::ReadingSlot {
        role: ReadingRole::Gospel,
        exchanges,
    };
    let fixed = TemplateItemKind::Song {
        arrangement: arrangement(1),
    };
    vec![
        song_slot(start, "Entrance", Requirement::Required),
        of(1, "Gospel", Requirement::Required, gospel),
        reading_slot(start + 2, "Psalm", ReadingRole::ResponsorialPsalm),
        of(3, "Santo", Requirement::Required, fixed),
        response(start + 4, "Kyrie", entry),
        presentation(start + 5, "Notices", 950),
        of(6, "Homily", Requirement::Always, TemplateItemKind::Hold),
    ]
}

const T_GOSPEL: usize = 1;
const T_RESPONSE: usize = 4;
const T_HOLD: usize = 6;

/// Plan 2 from a Cebuano template with one item of every kind.
fn from_every_kind() -> MassPlans {
    let mut plans = plans_with_a_sunday();
    let items = every_template_item(510, 900, gospel_exchanges());
    from_template(&mut plans, 2, &template(500, "Cebuano", items));
    plans
}

fn every_kind_in_english() -> MassTemplate {
    let items = every_template_item(610, 901, english_exchanges());
    template(600, "English", items)
}

#[test]
fn an_untouched_template_item_of_any_kind_is_not_listed_as_left_behind() {
    let plans = from_every_kind();
    assert_eq!(left_behind(&plans, &every_kind_in_english()), []);
}

#[test]
fn an_added_item_of_any_kind_is_listed_when_the_target_lacks_it() {
    let mut plans = from_every_kind();
    let first = plan(&plans, 2).sections().sections()[0].id();
    let source = |entry| ItemContent::Response {
        header: HeaderChoice::Inherit,
        chosen: false,
        source: EntrySource::Linked(response_id(entry)),
    };
    let own_song = ItemContent::Song(SongContent {
        song: Some(ChosenSong::Own(lyrics())),
        ..SongContent::default()
    });
    let mut added: Vec<PlanItem> = empty_items();
    for (n, content) in [(120, source(902)), (121, own_song), (122, source(901))] {
        added.push(PlanItem::added(item_id(n), "Added".into(), content).expect("item"));
    }
    // An added response without an entry holds nothing but its title, and the
    // target has the entry of the last one.
    let titled = [added[RESPONSE].id(), item_id(122)];
    let expected: Vec<_> = added
        .iter()
        .map(|item| match item.id() {
            id if titled.contains(&id) => NotCopied::Overrides(id),
            id => NotCopied::Item(id),
        })
        .collect();
    plans
        .edit_sections(plan_id(2), revision(3), &latest(), |sections| {
            for (index, item) in added.into_iter().enumerate() {
                sections.add_item(first, index, item)?;
            }
            Ok(())
        })
        .expect("items");
    assert_eq!(left_behind(&plans, &every_kind_in_english()), expected);
}

#[test]
fn a_relinked_response_never_takes_the_place_of_the_templates_own() {
    // The target has the entry the operator chose once.
    let target = template(600, "English", vec![response(610, "Amen", 902)]);
    for (relinked, entries) in [(0, [900, 902]), (1, [902, 900])] {
        let mut plans = plans_with_a_sunday();
        let responses = vec![
            response(510, "One", entries[0]),
            response(511, "Two", entries[1]),
        ];
        from_template(&mut plans, 2, &template(500, "Cebuano", responses));
        let item = at(&plans, relinked);
        plans
            .link_entry(
                plan_id(2),
                revision(3),
                item,
                response_entry(902),
                OnLocalContent::Refuse,
                &latest(),
            )
            .expect("link");
        assert_eq!(left_behind(&plans, &target), [NotCopied::Item(item)]);
    }
}

#[test]
fn an_added_item_never_takes_the_place_of_the_templates_own() {
    let psalm = ItemContent::Psalm {
        header: HeaderChoice::Inherit,
        psalm: PsalmContent::default(),
    };
    let notices = ItemContent::GeneralPresentation {
        context: None,
        source: EntrySource::Linked(GeneralPresentationId::from_entity(entity(950))),
    };
    let fixed_song = ItemContent::Song(SongContent {
        song: Some(ChosenSong::library(arrangement(1))),
        ..SongContent::default()
    });
    for content in [psalm, notices, fixed_song] {
        for index in [0, 7] {
            let mut plans = from_every_kind();
            let first = plan(&plans, 2).sections().sections()[0].id();
            let added =
                PlanItem::added(item_id(120), "Added".into(), content.clone()).expect("item");
            plans
                .edit_sections(plan_id(2), revision(3), &latest(), |sections| {
                    sections.add_item(first, index, added)
                })
                .expect("add");
            assert_eq!(
                left_behind(&plans, &every_kind_in_english()),
                [NotCopied::Item(item_id(120))]
            );
        }
    }
}

#[test]
fn renamed_slots_with_a_moment_or_role_are_still_paired_first_with_first() {
    let slots = |start| {
        vec![
            song_slot(start, "Gloria", Requirement::Optional),
            song_slot(start + 1, "Gloria", Requirement::Optional),
            reading_slot(start + 2, "Gospel", ReadingRole::Gospel),
            reading_slot(start + 3, "Gospel", ReadingRole::Gospel),
        ]
    };
    let mut plans = plans_with_a_sunday();
    from_template(&mut plans, 2, &template(500, "Cebuano", slots(510)));
    let item = ids(plan(&plans, 2));
    for (n, position) in [(3, 0), (4, 2)] {
        plans
            .set_item_title(plan_id(2), revision(n), item[position], "Mine".into())
            .expect("title");
    }
    let mut once = slots(610);
    once.remove(3);
    once.remove(1);
    assert_eq!(
        left_behind(&plans, &template(600, "English", once)),
        [
            NotCopied::Overrides(item[0]),
            NotCopied::Item(item[1]),
            NotCopied::Overrides(item[2]),
            NotCopied::Item(item[3]),
        ]
    );
}

#[test]
fn what_the_operator_changed_in_a_template_item_is_listed_as_left_behind() {
    let target = every_kind_in_english();
    let id = plan_id(2);
    let next = revision(3);
    let listed = |change: &dyn Fn(&mut MassPlans, &[MassItemId])| {
        let mut plans = from_every_kind();
        let item = ids(plan(&plans, 2));
        change(&mut plans, &item);
        left_behind(&plans, &target)
    };
    let item = ids(plan(&from_every_kind(), 2));
    // Every kind of item can have another title.
    for (position, renamed) in item.iter().enumerate() {
        let expected = match position {
            T_HOLD => NotCopied::Item(*renamed),
            _ => NotCopied::Overrides(*renamed),
        };
        let found = listed(&|plans, item| {
            plans
                .set_item_title(id, next, item[position], "Mine".into())
                .expect("title");
        });
        assert_eq!(found, [expected]);
        // Its own title again is no change.
        let same = listed(&|plans, item| {
            let title = items(plan(plans, 2))[position].title().clone();
            plans
                .set_item_title(id, next, item[position], title)
                .expect("title");
        });
        assert_eq!(same, []);
    }
    let kyrie = item[T_RESPONSE];
    let omitted = listed(&|plans, item| {
        plans
            .set_override(id, next, item[T_RESPONSE], Some(Override::Omit))
            .expect("omit");
    });
    assert_eq!(omitted, [NotCopied::Overrides(kyrie)]);
    let copied = listed(&|plans, item| {
        let mine = LocalContent::Response(words("Mine"));
        plans
            .customize(id, next, item[T_RESPONSE], revision(9000), mine)
            .expect("customize");
    });
    assert_eq!(copied, [NotCopied::Overrides(kyrie)]);
    let link = |plans: &mut MassPlans, item: &[MassItemId], entry| {
        let entry = response_entry(entry);
        let local = OnLocalContent::Refuse;
        plans
            .link_entry(id, next, item[T_RESPONSE], entry, local, &latest())
            .expect("link");
    };
    let relinked = listed(&|plans, item| link(plans, item, 902));
    assert_eq!(relinked, [NotCopied::Item(kyrie)]);
    // Linking the entry it has already, or the target's, leaves nothing behind.
    for entry in [900, 901] {
        assert_eq!(listed(&|plans, item| link(plans, item, entry)), []);
    }
    let credited = listed(&|plans, item| {
        let credits = Identification {
            credits: Some("Choir".into()),
            ..Identification::default()
        };
        plans
            .set_identification(id, next, item[0], credits)
            .expect("credits");
    });
    assert_eq!(credited, [NotCopied::Overrides(item[0])]);
    let own_song = listed(&|plans, item| {
        plans
            .set_own_lyrics(id, next, item[0], lyrics())
            .expect("own");
    });
    assert_eq!(own_song, [NotCopied::Item(item[0])]);
    for exchanges in [ReadingExchanges::default(), english_exchanges()] {
        let said = listed(&|plans, item| {
            let reading = ReadingContent {
                exchanges: exchanges.clone(),
                ..ReadingContent::default()
            };
            plans
                .set_reading(id, next, item[T_GOSPEL], reading)
                .expect("exchanges");
        });
        assert_eq!(said, [NotCopied::Reading(item[T_GOSPEL])]);
    }
}

#[test]
fn reuse_and_a_duplicate_in_the_same_language_keep_what_is_the_operators() {
    let mut plans = from_every_kind();
    let item = ids(plan(&plans, 2));
    let id = plan_id(2);
    plans
        .set_item_title(id, revision(3), item[T_HOLD], "Mine".into())
        .expect("title");
    let entry = response_entry(902);
    let local = OnLocalContent::Refuse;
    plans
        .link_entry(id, revision(4), item[T_RESPONSE], entry, local, &latest())
        .expect("link");
    plans
        .set_reading(id, revision(5), item[T_GOSPEL], ReadingContent::default())
        .expect("exchanges");
    plans
        .duplicate(id, new_plan(3, sunday_morning()), source(3000))
        .expect("duplicate");
    plans
        .create_celebration(
            celebration_id(5),
            revision(6),
            details("2027-01-03", "Later", Some(Season::Christmas)),
        )
        .expect("celebration");
    plans
        .reuse(
            id,
            celebration_id(5),
            new_plan(4, schedule("2027-01-03", "09:00", false)),
            source(4000),
        )
        .expect("reuse");
    for n in [2, 3, 4] {
        let mut expected = vec![(false, false); 7];
        expected[T_GOSPEL].1 = true;
        expected[T_RESPONSE].1 = true;
        expected[T_HOLD].0 = true;
        assert_eq!(marks(&plans, n), expected);
    }
}

/// Whether each item of plan `n` has a title, and an entry or exchanges, that
/// are the operator's.
fn marks(plans: &MassPlans, n: u16) -> Vec<(bool, bool)> {
    items(plan(plans, n))
        .into_iter()
        .map(|item| {
            let content = match item.content() {
                ItemContent::Reading { own_exchanges, .. } => *own_exchanges,
                ItemContent::Response { chosen, .. } => *chosen,
                _ => false,
            };
            (item.own_title(), content)
        })
        .collect()
}

#[test]
fn repeating_an_operation_with_the_same_value_keeps_what_is_the_operators() {
    let mut plans = from_every_kind();
    let item = ids(plan(&plans, 2));
    let id = plan_id(2);
    let mut expected = vec![(false, false); 7];
    expected[T_GOSPEL].1 = true;
    expected[T_RESPONSE].1 = true;
    expected[T_HOLD].0 = true;
    for n in [10, 20] {
        plans
            .set_item_title(id, revision(n), item[T_HOLD], "Mine".into())
            .expect("title");
        let entry = response_entry(902);
        let local = OnLocalContent::Refuse;
        plans
            .link_entry(
                id,
                revision(n + 1),
                item[T_RESPONSE],
                entry,
                local,
                &latest(),
            )
            .expect("link");
        plans
            .set_reading(
                id,
                revision(n + 2),
                item[T_GOSPEL],
                ReadingContent::default(),
            )
            .expect("exchanges");
        assert_eq!(marks(&plans, 2), expected);
    }
}

#[test]
fn a_chosen_response_stays_chosen_while_its_copy_comes_and_goes() {
    let mut plans = from_every_kind();
    let item = at(&plans, T_RESPONSE);
    let id = plan_id(2);
    let chosen = |plans: &MassPlans| marks(plans, 2)[T_RESPONSE].1;
    let mine = |text| LocalContent::Response(words(text));
    let entry = response_entry(902);
    let local = OnLocalContent::Refuse;
    plans
        .link_entry(id, revision(10), item, entry, local, &latest())
        .expect("link");
    assert!(chosen(&plans));
    plans
        .customize(id, revision(11), item, revision(9020), mine("One"))
        .expect("customize");
    assert!(chosen(&plans));
    plans
        .edit_local(id, revision(12), item, mine("Two"))
        .expect("edit");
    assert!(chosen(&plans));
    plans
        .return_to_library(id, revision(13), item, &latest())
        .expect("return");
    assert!(chosen(&plans));
    plans
        .customize(id, revision(14), item, revision(9020), mine("Three"))
        .expect("customize again");
    plans
        .promote(id, revision(15), item, mine("Three"), revision(9021))
        .expect("promote");
    assert!(chosen(&plans));
}

#[test]
fn private_words_stay_out_of_debug_text_and_messages() {
    assert_eq!(
        format!("{:?}", PrivateText::from("Wait for the choir")),
        "PrivateText(..)"
    );
    let refused = MassPlanError::UnknownEntry {
        entry: response_entry(900),
        item: "Secret".into(),
    };
    assert!(!format!("{refused} {refused:?}").contains("Secret"));
}
