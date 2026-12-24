//! T3.9a acceptance tests for what each kind of Mass item holds.

mod common;

use common::*;
use domain::identity::{
    ExchangeId, ManagedAssetId, MassItemId, OccurrenceId, PresentationSlideId, ResponseEntryId,
    SectionId,
};
use domain::mass_planning::{
    ChosenSong, EntryRevisions, EntrySource, Finding, Gap, HeaderChoice, Identification,
    ItemContent, LocalContent, MassPlan, MassPlanError, MassPlans, MassTemplate, NotCopied,
    OnSongCopy, Outcome, Override, PlanField, PlanItem, PsalmContent, ReadingContent,
    ReadingExchanges, ReadingRole, Requirement, Season, SequenceCue, SongContent, SongCopy,
    TemplateItem, TemplateItemError, TemplateItemKind,
};
use domain::mass_sections::MassSections;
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
        verses: vec!["Bulahan ka".into(), "Ang imong asawa".into()],
        projected: false,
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
        SequenceCue::Prompt(prompt("Tindog ang tanan")),
        SequenceCue::Response {
            header: HeaderChoice::Own("Tubag".into()),
            response: said("Amen"),
        },
        SequenceCue::Slide(text_slide("Pagpanalangin sa kandila")),
        SequenceCue::Wait {
            label: Some("Procession".into()),
        },
        SequenceCue::Hold { label: None },
        SequenceCue::Blackout { label: None },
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
            OnSongCopy::Refuse,
        )
        .expect("song");
    plans
        .customize_song(id, revision(11), item[SONG], song_copy())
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
            song: Some(ChosenSong {
                arrangement: arrangement(1),
                copy: Some(song_copy()),
            }),
        })
    );
    assert_eq!(
        content(&plans, 2, READING),
        ItemContent::Reading {
            role: None,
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
        plans.choose_arrangement(id, next, item[HOLD], None, OnSongCopy::Refuse),
        refused(HOLD)
    );
    assert_eq!(
        plans.customize_song(id, next, item[READING], song_copy()),
        refused(READING)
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
            plans.link_entry(id, next, item[position], entry, &latest()),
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
        plans.customize_song(id, revision(10), item, song_copy()),
        Err(MassPlanError::NoArrangement(item))
    );
    plans
        .choose_arrangement(
            id,
            revision(10),
            item,
            Some(arrangement(1)),
            OnSongCopy::Refuse,
        )
        .expect("song");
    assert_eq!(
        plans.edit_song_copy(id, revision(11), item, lyrics()),
        Err(MassPlanError::NotChanged(item))
    );
    plans
        .customize_song(id, revision(11), item, song_copy())
        .expect("copy");
    assert_eq!(
        plans.customize_song(id, revision(12), item, song_copy()),
        Err(MassPlanError::ChangedForThisMass(item))
    );
    let mut changed = lyrics();
    changed
        .set_section_lyrics(section(1), "One\nTwo".into())
        .expect("lyrics");
    plans
        .edit_song_copy(id, revision(12), item, changed.clone())
        .expect("edit");
    let chosen = song(&plans, SONG).song.expect("a Song");
    assert_eq!(chosen.arrangement, arrangement(1));
    let copy = chosen.copy.expect("a copy");
    assert_eq!(copy.base, revision(7000));
    assert_eq!(copy.lyrics, changed);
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
        Err(MassPlanError::SongCopy(SongLibraryError::DuplicateSection(
            section(1)
        )))
    );
    assert_eq!(
        attempt(&|lyrics| lyrics.sequence[1].id = occurrence(1)),
        Err(MassPlanError::SongCopy(
            SongLibraryError::DuplicateOccurrence(occurrence(1))
        ))
    );
    assert_eq!(
        attempt(&|lyrics| lyrics.sequence[1].section = section(9)),
        Err(MassPlanError::SongCopy(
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
            plans.choose_arrangement(id, revision(30), item, chosen, OnSongCopy::Refuse),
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
            OnSongCopy::Discard,
        )
        .expect("return");
    let returned = song(&plans, SONG);
    assert_eq!(
        returned.song,
        Some(ChosenSong {
            arrangement: arrangement(1),
            copy: None,
        })
    );
    assert_eq!(returned.identification.title.as_deref(), Some("Dalaygon"));

    // Another Song is not presented under the title and credits of this one.
    let mut plans = before;
    plans
        .choose_arrangement(
            id,
            revision(30),
            item,
            Some(arrangement(2)),
            OnSongCopy::Discard,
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
            song: Some(ChosenSong {
                arrangement: arrangement(2),
                copy: None,
            }),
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
            vec![SequenceCue::Wait {
                label: Some(" ".into()),
            }],
        )
        .expect("sequence");
    for (position, empty) in empty_items().iter().enumerate().take(SEQUENCE) {
        assert_eq!(&content(&plans, 2, position), empty.content());
    }
    assert_eq!(
        content(&plans, 2, SEQUENCE),
        ItemContent::CustomSequence(vec![SequenceCue::Wait { label: None }])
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
    let image = SequenceCue::Slide(SlideContent::Image {
        image: Some(ManagedAssetId::from_entity(entity(5))),
        header: None,
        caption: None,
        description: None,
    });
    assert_eq!(
        plans.set_sequence(plan_id(2), revision(10), item, vec![image]),
        Err(MassPlanError::ContentNotAllowed(item))
    );
    let header = SequenceCue::Response {
        header: HeaderChoice::Own(" ".into()),
        response: said("Amen"),
    };
    assert_eq!(
        plans.set_sequence(plan_id(2), revision(10), item, vec![header]),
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
    assert!(matches!(
        plans.link_entry(id, revision(31), item, response_entry(903), &latest()),
        Err(MassPlanError::UnknownEntry { .. })
    ));
    assert_eq!(plans, before);

    plans
        .link_entry(id, revision(31), item, response_entry(901), &latest())
        .expect("replace");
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
    plans
        .link_entry(
            id,
            revision(31),
            notices,
            presentation_entry(950),
            &latest(),
        )
        .expect("link");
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
    assert_eq!(marked(4), [READING, PSALM_ITEM]);

    // Changing a Psalm reviews it, as it does a Reading.
    let item = ids(plan(&plans, 4));
    let mut verses = psalm();
    verses.verses.pop();
    plans
        .set_psalm(plan_id(4), revision(40), item[PSALM_ITEM], verses)
        .expect("psalm");
    assert_eq!(plan(&plans, 4).readings_needing_review(), [item[READING]]);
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
            OnSongCopy::Refuse,
        )
        .expect("song");
    plans
        .customize_song(id, revision(5), item[0], song_copy())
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
            song: Some(ChosenSong {
                arrangement: arrangement(1),
                copy: None,
            }),
        })
    );
    assert_eq!(
        content(&plans, 3, 1),
        ItemContent::Reading {
            role: Some(ReadingRole::Gospel),
            reading: ReadingContent {
                exchanges: english_exchanges(),
                ..ReadingContent::default()
            },
        }
    );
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
            OnSongCopy::Refuse,
        )
        .expect("song");
    let silent = SongCopy {
        base: revision(7000),
        lyrics: ArrangementLyrics {
            sequence: Vec::new(),
            ..lyrics()
        },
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
                verses: vec!["One".into(), " ".into()],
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
                SequenceCue::Prompt(prompt(" ")),
                SequenceCue::Slide(text_slide("Text")),
                SequenceCue::Slide(text_slide(" ")),
                SequenceCue::Response {
                    header: HeaderChoice::Inherit,
                    response: said(""),
                },
                SequenceCue::Wait { label: None },
            ],
        )
        .expect("sequence");
    assert_eq!(
        plans.findings(id),
        Ok(vec![
            gap(SONG, Gap::EmptySongCopy),
            gap(READING, Gap::NoPassage),
            gap(
                READING,
                Gap::Response(ResponseFinding::BlankResponse(exchange_id(70)))
            ),
            gap(PSALM_ITEM, Gap::NoRefrain),
            gap(PSALM_ITEM, Gap::BlankVerse(1)),
            gap(
                RESPONSE,
                Gap::Response(ResponseFinding::BlankResponse(exchange_id(80)))
            ),
            gap(NOTICE, Gap::Presentation(PresentationFinding::NoSlide)),
            gap(SEQUENCE, Gap::BlankCue(0)),
            gap(SEQUENCE, Gap::BlankCue(2)),
            gap(SEQUENCE, Gap::BlankCue(3)),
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
    assert!(!findings.contains(&gap(SEQUENCE, Gap::BlankCue(0))));
}

#[test]
fn saving_the_earlier_content_back_undoes_an_edit() {
    let mut plans = filled();
    let earlier: MassSections<PlanItem> = plan(&plans, 2).sections().clone();
    let item = at(&plans, SONG);
    plans
        .choose_arrangement(
            plan_id(2),
            revision(30),
            item,
            Some(arrangement(2)),
            OnSongCopy::Discard,
        )
        .expect("another");
    plans
        .set_sequence(plan_id(2), revision(31), at(&plans, SEQUENCE), Vec::new())
        .expect("empty");
    let back = earlier.clone();
    plans
        .edit_sections(plan_id(2), revision(32), &latest(), |sections| {
            *sections = back;
            Ok(())
        })
        .expect("undo");
    assert_eq!(plan(&plans, 2).sections(), &earlier);
}
