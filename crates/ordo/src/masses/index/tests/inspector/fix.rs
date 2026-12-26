//! **Fix pagination** from the Inspector to the words of a Cue and back, and
//! the Theme of an item (T3.12c).

use domain::{
    identity::{GeneralPresentationId, OccurrenceId, ResponseEntryId, SectionId},
    mass_planning::{Identification, LinkedEntry, PlanRecord},
    song_library::{ArrangementLyrics, OccurrenceDraft, SectionDraft},
    themes::{Lettering, RoleStyle, RoleStyles, TextColors, TextRole},
};
use gpui::App;
use storage::{GeneralPresentationContent, ResponseEntryContent};

use super::{
    rows::{assert_row, input, library_song, undo, widen},
    *,
};
use crate::{
    library::{
        binding::Input, general_presentations::editor::Slot as SlideText,
        responses_prayers::editor::Slot as EntryText,
    },
    masses::{
        index::tests::planner::{opened, revisions},
        item_editors::{Part, PsalmText},
    },
    shell::rail::Destination,
};

const FIX: &str = "button-Fix pagination";
const TOO_TALL: &str = "inspector-Slide-Doesn\u{2019}t fit the screen";
/// More lines than a Slide of lyrics holds.
const FIVE_LINES: &str = "Ave\nMaria\ngratia\nplena\nDominus";
/// Wider than the screen in [`huge`].
const LONG: &str = "Supercalifragilisticexpialidocious";

/// Every text but the lyrics in letters so large that one long word is cut.
fn huge() -> ThemeSettings {
    let black = ordo_black();
    let style = |role| black.settings().style(role).clone();
    let sized = |size| RoleStyle::new(vec![size], Lettering::atkinson(400)).expect("sizes");
    let large = || sized(200);
    let roles = RoleStyles {
        lyrics: style(TextRole::Lyrics),
        response: large(),
        psalm: large(),
        reading_passage: large(),
        general_text: large(),
        title: large(),
        song_title: sized(150),
        subtitle: style(TextRole::Subtitle),
        meta: style(TextRole::Meta),
        label: style(TextRole::Label),
        citation: style(TextRole::Citation),
    };
    ThemeSettings::new(
        roles,
        TextColors::uniform(Rgb::WHITE),
        Background::Solid(Rgb::BLACK),
        black.settings().layout(),
        black.settings().safe_area(),
    )
    .expect("valid settings")
}

/// Saves the plan as `change` leaves it.
fn change(parish: &mut Parish<'_>, plan: MassPlanId, change: impl FnOnce(&mut MassPlanContent)) {
    let executor = parish.cx.foreground_executor().clone();
    let read = parish.slot.with(|storage| storage.mass_plan(plan));
    let record = executor.block_test(read.expect("open")).expect("plan");
    let mut content = MassPlanContent::from(&record.plan);
    change(&mut content);
    let session = HistorySessionId::from_entity(fresh_entity());
    let parent = record.plan.revision();
    let saved = parish
        .slot
        .with(|storage| storage.save_mass_plan(plan, content, session, parent));
    executor.block_test(saved.expect("open")).expect("saved");
}

fn in_huge_text(parish: &mut Parish<'_>, plan: MassPlanId) {
    let theme = theme(parish, "Huge", huge(), None);
    change(parish, plan, |content| content.details.theme = Some(theme));
}

/// Two sections, each sung once.
fn sung(first: &str, second: &str) -> ArrangementLyrics {
    let sections = [first, second]
        .map(|words| SectionDraft::labeled(SectionId::from_entity(fresh_entity()), "Verse", words));
    let sequence = sections
        .iter()
        .map(|held| OccurrenceDraft::new(OccurrenceId::from_entity(fresh_entity()), held.id))
        .collect();
    ArrangementLyrics {
        sections: sections.into(),
        sequence,
    }
}

/// Opens `destination` from the rail.
fn go(page: &mut Opened<'_>, destination: Destination) {
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.open(destination, window, cx));
    });
    settle(page.vcx);
}

/// Back to the planner of `plan`, which waits for the words being saved.
#[track_caller]
fn back_to(page: &mut Opened<'_>, plan: MassPlanId) {
    go(page, Destination::Masses);
    for _ in 0..200 {
        settle(page.vcx);
        if opened(page) == Some(plan) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the Mass never came back; toasts: {:?}", page.toasts());
}

/// Waits until `input` is drawn and holds the keyboard.
#[track_caller]
fn wait_typing(page: &mut Opened<'_>, input: impl Fn(&ShellView, &App) -> Option<Input>) {
    let shell = page.shell.clone();
    for _ in 0..200 {
        settle(page.vcx);
        let there = page.vcx.update(|window, cx| {
            let input = input(shell.read(cx), cx);
            input.is_some_and(|input| input.is_focused(window, cx))
        });
        if there {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the words never took the keyboard");
}

/// Waits until the lyrics of an Arrangement hold the keyboard, and gives the
/// section and Slide they are at.
#[track_caller]
fn wait_lyrics(page: &mut Opened<'_>) -> (Option<SectionId>, usize) {
    let shell = page.shell.clone();
    wait_typing(page, |shell, cx| {
        let editor = shell.arrangement_editor()?.read(cx);
        editor.lyric_area().map(Input::Area)
    });
    shell.read_with(page.vcx, |shell, cx| {
        let editor = shell.arrangement_editor().expect("the editor").read(cx);
        (editor.selected_section(), editor.selected_slide())
    })
}

/// The frames of the item called `title`, walked from its rows and then with
/// the Inspector's buttons, which must agree.
#[track_caller]
fn walk_both_ways(page: &mut Opened<'_>, title: &str) -> Vec<(&'static str, String)> {
    let walked = walk(page, title);
    let count = walked.len();
    for (row, shown) in walked.iter().enumerate() {
        page.click(&format!("cue-row-{}", row + 1));
        let (_, _, kind, screen) = wait_cue(page, row + 1);
        assert_eq!((kind, screen), *shown, "row {}", row + 1);
        assert_row(page, row + 1, count);
    }
    walked
}

#[gpui::test]
fn t3_12_e2e_every_cue_is_walked_and_a_slide_that_does_not_fit_is_fixed_where_its_words_are(
    cx: &mut TestAppContext,
) {
    let lyrics = sung(FIVE_LINES, "Amen");
    let first = lyrics.sections[0].id;
    let (mut page, plan) = open(cx, "fix-e2e", |parish| {
        let week = week(parish);
        let song = library_song(parish, lyrics);
        let added = vec![
            item(item_id(), "lihim Awit", song),
            item(item_id(), "lihim Tubag", prompted()),
        ];
        add_to_plan(parish, week.early, added, None);
        week.early
    });
    open_early(&mut page);
    widen(&mut page);

    let answered = walk_both_ways(&mut page, "lihim Tubag");
    assert_eq!(kinds(&answered), ["Private prompt", "Response"]);
    assert_eq!(answered[0].1, "black");
    assert_frame(&answered, 1, "Amen");
    assert!(!page.present(FIX));
    let before = walk_both_ways(&mut page, "lihim Awit");
    assert_eq!(kinds(&before), ["Song title", "Lyrics", "Lyrics"]);
    assert_frame(&before, 1, "Dominus");
    assert!(!page.present(FIX), "Cue 3 fits");

    page.click("cue-row-2");
    wait_cue(&mut page, 2);
    assert!(page.present(TOO_TALL));
    page.click(FIX);
    assert_eq!(wait_lyrics(&mut page), (Some(first), 0));
    let shell = page.shell.clone();
    let editor = shell.read_with(page.vcx, |shell, _| shell.arrangement_editor().cloned());
    let split = editor
        .expect("the editor")
        .update(page.vcx, |editor, cx| editor.split_selected_slide(cx));
    split.expect("split");

    back_to(&mut page, plan);
    let back = wait_seen(&mut page, |(at, count, ..)| (*at, *count) == (2, 4));
    assert!(!back.3.contains("Dominus"), "{back:?}");
    wait_for_selector(&mut page, "inspector-Slide-Fits");
    assert!(!page.present(FIX));
    assert_row(&mut page, 2, 4);
    // Its item is still selected, so the walk starts from the first row.
    page.click("cue-row-1");
    wait_cue(&mut page, 1);
    let after = walk_both_ways(&mut page, "lihim Awit");
    assert_eq!(after[0], before[0]);
    assert_frame(&after, 1, "Ave");
    assert_frame(&after, 2, "Dominus");
    assert_eq!(after[3], before[2]);

    let dir = page.shut();
    let (mut page, ()) = open_at(cx, dir, |_| {}, |_| {});
    page.wait_ready();
    open_early(&mut page);
    widen(&mut page);
    assert_eq!(walk_both_ways(&mut page, "lihim Awit"), after);
    assert_eq!(walk_both_ways(&mut page, "lihim Tubag"), answered);
    for (kind, screen) in after.iter().chain(&answered) {
        assert!(
            !screen.contains(PRIVATE),
            "the {kind} frame reads {screen:?}"
        );
    }
    page.close();
}

#[gpui::test]
fn words_held_by_the_item_are_fixed_in_its_own_pane(cx: &mut TestAppContext) {
    let [song, psalm, reading, response, told_id] = std::array::from_fn(|_| item_id());
    let lyrics = sung("Amen", FIVE_LINES);
    let section = lyrics.sections[1].id;
    let verse = PsalmVerseId::from_entity(fresh_entity());
    let (closing, answer) = (exchange(None, LONG), exchange(None, LONG));
    let (closing_id, answer_id) = (closing.id, answer.id);
    let slide = PresentationSlide {
        id: PresentationSlideId::from_entity(fresh_entity()),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: None,
            body: LONG.to_owned(),
            footer: None,
        },
    };
    let slide_id = slide.id;
    let added = vec![
        item(
            song,
            "Awit",
            ItemContent::Song(SongContent {
                moment: None,
                identification: Identification {
                    title: Some(LONG.to_owned()),
                    ..Identification::default()
                },
                song: Some(ChosenSong::Own(lyrics)),
            }),
        ),
        item(
            psalm,
            "Salmo",
            ItemContent::Psalm {
                header: HeaderChoice::Hide,
                psalm: PsalmContent {
                    reference: None,
                    refrain: Some(LONG.to_owned()),
                    verses: vec![PsalmVerse {
                        id: verse,
                        text: LONG.into(),
                    }],
                    projected: true,
                },
            },
        ),
        item(
            reading,
            "Basa",
            ItemContent::Reading {
                role: None,
                own_exchanges: true,
                reading: ReadingContent {
                    title: Some(LONG.to_owned()),
                    reference: None,
                    text: Some(LONG.into()),
                    projected: true,
                    acclamation: None,
                    exchanges: ReadingExchanges {
                        opening: Vec::new(),
                        closing: vec![closing],
                    },
                },
            },
        ),
        item(
            response,
            "Tubag",
            ItemContent::Response {
                header: HeaderChoice::Hide,
                chosen: false,
                source: EntrySource::Own(ResponseContent {
                    role: LiturgicalRole::Greeting,
                    language: "Cebuano".to_owned(),
                    header: HeaderChoice::Hide,
                    exchanges: vec![answer],
                }),
            },
        ),
        item(
            told_id,
            "Pahibalo",
            ItemContent::GeneralPresentation {
                context: None,
                source: EntrySource::Own(PresentationContent {
                    slides: vec![slide],
                    ..PresentationContent::default()
                }),
            },
        ),
    ];
    let (mut page, ()) = open(cx, "fix-pane", |parish| {
        let week = week(parish);
        add_to_plan(parish, week.early, added, None);
        in_huge_text(parish, week.early);
        change(parish, week.early, |content| {
            content.title_cue.enabled = true;
            content.title_cue.title = Some(LONG.to_owned());
        });
    });
    open_early(&mut page);
    widen(&mut page);

    let refrain = Slot::Psalm(psalm, PsalmText::Refrain);
    let reads = |text| Slot::Reading(reading, text);
    let answers = |item, of| Slot::Exchange(item, of, Part::Response);
    let routes: [(&str, Vec<Option<Slot>>); 5] = [
        (
            "Awit",
            vec![
                Some(Slot::SongTitle(song)),
                None,
                Some(Slot::Words(song, section)),
            ],
        ),
        (
            "Salmo",
            vec![
                Some(refrain),
                Some(Slot::Psalm(psalm, PsalmText::Verse(verse))),
                Some(refrain),
            ],
        ),
        (
            "Basa",
            vec![
                Some(reads(ReadingText::Title)),
                Some(reads(ReadingText::Passage)),
                Some(answers(reading, closing_id)),
            ],
        ),
        ("Tubag", vec![Some(answers(response, answer_id))]),
        (
            "Pahibalo",
            vec![Some(Slot::Slide(told_id, SlideText::Body(slide_id)))],
        ),
    ];
    for (title, cues) in routes {
        page.click(&format!("outline-item-{title}"));
        assert_eq!(wait_cue(&mut page, 1).1, cues.len(), "{title}");
        for (at, slot) in (1..).zip(cues) {
            page.click(&format!("cue-row-{at}"));
            wait_cue(&mut page, at);
            assert_eq!(page.present(FIX), slot.is_some(), "{title}, Cue {at}");
            let Some(slot) = slot else {
                continue;
            };
            page.click(FIX);
            let words = input(&mut page, slot);
            wait_typing(&mut page, |_, _| Some(words.clone()));
            assert_eq!(wait_cue(&mut page, at).0, at, "the Cue stays selected");
        }
    }

    page.click("outline-lead");
    assert_eq!(wait_cue(&mut page, 1).2, "Celebration title");
    page.click(FIX);
    wait_typing(&mut page, |shell, cx| {
        let planner = shell.masses().read(cx).planner()?;
        planner.read(cx).title_input()
    });
    page.close();
}

#[gpui::test]
fn an_inspector_that_stands_over_the_words_gives_way_to_them(cx: &mut TestAppContext) {
    let id = item_id();
    let lyrics = sung(FIVE_LINES, "Amen");
    let section = lyrics.sections[0].id;
    let (mut page, ()) = open(cx, "fix-small", |parish| {
        let week = week(parish);
        let song = ItemContent::Song(SongContent {
            moment: None,
            identification: Identification::default(),
            song: Some(ChosenSong::Own(lyrics)),
        });
        add_to_plan(parish, week.early, vec![item(id, "Awit", song)], None);
    });
    open_early(&mut page);
    page.click("outline-item-Awit");
    wait_cue(&mut page, 1);
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    let shell = page.shell.clone();
    shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);
    page.click("plan-open-Inspector");
    for _ in 0..3 {
        if page.present(TOO_TALL) {
            break;
        }
        page.click(NEXT);
        wait_seen(&mut page, |_| true);
    }
    for _ in 0..8 {
        if focused_button(&mut page).is_some() {
            break;
        }
        page.press("tab");
    }
    scroll_to(&mut page, FIX, "overlay-body-Inspector");
    page.click(FIX);

    assert!(!page.present("overlay-body-Inspector"));
    let words = input(&mut page, Slot::Words(id, section));
    wait_typing(&mut page, |_, _| Some(words.clone()));
    page.close();
}

/// A Library response of a prompt and a long word, and a presentation whose
/// second Slide is a long word, each linked by an item in huge text.
struct Linked {
    plan: MassPlanId,
    response: (ResponseEntryId, ExchangeId),
    told: (GeneralPresentationId, PresentationSlideId),
}

fn linked_entries(parish: &mut Parish<'_>) -> Linked {
    let week = week(parish);
    let executor = parish.cx.foreground_executor().clone();
    let asked = exchange(Some((PromptSpeaker::Lector, "lihim")), LONG);
    let asked_id = asked.id;
    let made = parish.slot.with(|storage| {
        storage.create_response_entry(ResponseEntryContent {
            name: "Tubag".to_owned(),
            content: ResponseContent {
                role: LiturgicalRole::Greeting,
                language: "Cebuano".to_owned(),
                header: HeaderChoice::Hide,
                exchanges: vec![asked],
            },
        })
    });
    let made = executor.block_test(made.expect("open")).expect("entry");
    let response = made.entry;
    let slides = ["Kasal", LONG].map(|body| PresentationSlide {
        id: PresentationSlideId::from_entity(fresh_entity()),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: None,
            body: body.to_owned(),
            footer: None,
        },
    });
    let long = slides[1].id;
    let made = parish.slot.with(|storage| {
        storage.create_general_presentation(GeneralPresentationContent {
            name: "Pahibalo".to_owned(),
            content: PresentationContent {
                slides: slides.into(),
                ..PresentationContent::default()
            },
        })
    });
    let told = executor.block_test(made.expect("open")).expect("entry");
    let told = told.entry;

    let answers = ItemContent::Response {
        header: HeaderChoice::Hide,
        chosen: false,
        source: EntrySource::Linked(response.id()),
    };
    let bound = (LinkedEntry::Response(response.id()), response.revision());
    let added = vec![item(item_id(), "Tubag", answers)];
    add_to_plan(parish, week.early, added, Some(bound));
    let tells = ItemContent::GeneralPresentation {
        context: None,
        source: EntrySource::Linked(told.id()),
    };
    let bound = (LinkedEntry::Presentation(told.id()), told.revision());
    let added = vec![item(item_id(), "Pahibalo", tells)];
    add_to_plan(parish, week.early, added, Some(bound));
    in_huge_text(parish, week.early);
    Linked {
        plan: week.early,
        response: (response.id(), asked_id),
        told: (told.id(), long),
    }
}

/// Selects the second Cue of the item called `title`.
#[track_caller]
fn second_cue(page: &mut Opened<'_>, title: &str) {
    page.click(&format!("outline-item-{title}"));
    assert_eq!(wait_cue(page, 1).1, 2, "{title}");
    page.click(NEXT);
    wait_cue(page, 2);
}

#[gpui::test]
fn the_words_of_a_linked_entry_are_fixed_in_the_library_and_the_cue_is_kept(
    cx: &mut TestAppContext,
) {
    let (mut page, linked) = open(cx, "fix-linked", linked_entries);
    open_early(&mut page);

    second_cue(&mut page, "Tubag");
    wait_for_selector(&mut page, FIX);
    page.click(FIX);
    let (entry, asked) = linked.response;
    wait_typing(&mut page, |shell, cx| {
        let browser = shell.prayers().read(cx);
        assert_eq!(browser.selected(), Some(entry));
        let editor = browser.editor()?;
        editor.read(cx).input_of(EntryText::Response(asked))
    });
    page.press("ctrl-a");
    page.vcx.simulate_input("Amen.");
    back_to(&mut page, linked.plan);
    let (_, count, kind, screen) = wait_cue(&mut page, 2);
    assert_eq!((count, kind), (2, "Response"));
    // The Mass shows the version it had until the operator takes the newer.
    assert!(screen.contains("Supercali"), "{screen}");
    let newer = "The Library has a newer version. Use it under Source, then check this slide \
                 again.";
    assert_no_way(&mut page, newer);
    page.click("button-Use the Library\u{2019}s newer version");
    let taken = wait_seen(&mut page, |(.., screen)| screen.contains("Amen."));
    assert_eq!((taken.0, taken.1), (2, 2));
    wait_for_selector(&mut page, "inspector-Slide-Fits");
    assert!(!page.present(&format!("inspector-fix-none-{newer}")));
    wait_saved(&mut page);

    second_cue(&mut page, "Pahibalo");
    wait_for_selector(&mut page, FIX);
    page.click(FIX);
    let (entry, slide) = linked.told;
    wait_typing(&mut page, |shell, cx| {
        let browser = shell.presentations().read(cx);
        assert_eq!(browser.selected(), Some(entry));
        let editor = browser.editor()?;
        editor.read(cx).input_of(SlideText::Body(slide))
    });
    back_to(&mut page, linked.plan);
    let (_, count, _, screen) = wait_cue(&mut page, 2);
    assert_eq!(count, 2);
    assert!(screen.contains("Supercali"), "{screen}");
    page.close();
}

#[track_caller]
fn assert_no_way(page: &mut Opened<'_>, why: &str) {
    wait_for_selector(page, &format!("inspector-fix-none-{why}"));
    assert!(!page.present(FIX), "{why}");
}

const ARCHIVED: &str = "Its words are archived in the Library. Restore them there, or customize \
                        this item for this Mass.";

#[gpui::test]
fn an_owner_that_is_archived_says_so_instead_of_leading_there(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "fix-archived", |parish| {
        let linked = linked_entries(parish);
        let song = library_song(parish, sung(FIVE_LINES, "Amen"));
        let ItemContent::Song(content) = &song else {
            panic!("a Song");
        };
        let arrangement = content.song.as_ref().and_then(ChosenSong::arrangement);
        add_to_plan(
            parish,
            linked.plan,
            vec![item(item_id(), "Awit", song)],
            None,
        );
        let executor = parish.cx.foreground_executor().clone();
        let library = parish.library.clone();
        let archived = library.update(parish.cx, |store, cx| {
            store.archive_arrangement(arrangement.expect("linked"), cx)
        });
        executor.block_test(archived).expect("archived");
        let (entry, _) = linked.response;
        let archived = parish
            .slot
            .with(|storage| storage.archive_response_entry(entry));
        executor
            .block_test(archived.expect("open"))
            .expect("archived");
    });
    open_early(&mut page);

    second_cue(&mut page, "Tubag");
    assert_no_way(&mut page, ARCHIVED);
    page.click("outline-item-Awit");
    wait_cue(&mut page, 1);
    page.click(NEXT);
    wait_cue(&mut page, 2);
    assert_no_way(&mut page, ARCHIVED);
    page.close();
}

#[gpui::test]
fn an_entry_the_library_lost_leads_nowhere_and_says_so(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "fix-lost", linked_entries);
    page.source.lose_entries.set(true);
    open_early(&mut page);
    second_cue(&mut page, "Tubag");
    assert_no_way(&mut page, "Its words are no longer in the Library.");
    page.close();
}

#[gpui::test]
fn a_read_only_mass_offers_neither_and_says_what_applies(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "fix-read-only", |parish| {
        let linked = linked_entries(parish);
        parish.archive(PlanRecord::Plan(linked.plan));
    });
    page.tab(2);
    open_early(&mut page);
    second_cue(&mut page, "Tubag");
    assert_no_way(&mut page, READ_ONLY);
    assert!(page.present("item-theme-Follows the Mass Theme: Huge"));
    assert!(!page.present("item-theme"));
    page.close();
}

#[gpui::test]
fn words_typed_there_are_saved_on_the_way_back_to_the_nearest_cue(cx: &mut TestAppContext) {
    let lyrics = sung("Amen", &format!("Kanta\n\n{FIVE_LINES}"));
    let second = lyrics.sections[1].id;
    let (mut page, plan) = open(cx, "fix-nearest", |parish| {
        let week = week(parish);
        let song = library_song(parish, lyrics);
        add_to_plan(
            parish,
            week.early,
            vec![item(item_id(), "Awit", song)],
            None,
        );
        week.early
    });
    open_early(&mut page);
    let walked = walk(&mut page, "Awit");
    assert_frame(&walked, 3, "Dominus");
    page.click(FIX);
    assert_eq!(wait_lyrics(&mut page), (Some(second), 1));
    page.press("ctrl-a");
    page.vcx.simulate_input("Kanta");

    back_to(&mut page, plan);
    let back = wait_seen(&mut page, |(_, count, ..)| *count == 3);
    assert_eq!(back.0, 3, "the nearest Cue");
    assert!(back.3.contains("Kanta"), "{back:?}");
    page.close();
}

#[gpui::test]
fn leaving_the_library_for_another_page_forgets_the_way_back(cx: &mut TestAppContext) {
    let (mut page, linked) = open(cx, "fix-forgotten", linked_entries);
    open_early(&mut page);
    second_cue(&mut page, "Tubag");
    wait_for_selector(&mut page, FIX);
    page.click(FIX);
    let (_, asked) = linked.response;
    wait_typing(&mut page, |shell, cx| {
        let editor = shell.prayers().read(cx).editor()?;
        editor.read(cx).input_of(EntryText::Response(asked))
    });
    go(&mut page, Destination::Themes);
    go(&mut page, Destination::Masses);
    assert_eq!(opened(&mut page), None);
    page.close();
}

#[gpui::test]
fn the_theme_of_an_item_is_one_choice_and_one_step_of_undo(cx: &mut TestAppContext) {
    let id = item_id();
    let (mut page, (plan, feast, old)) = open(cx, "fix-theme", |parish| {
        let week = week(parish);
        let blue = Rgb::parse("#203040").expect("color");
        let solid = ordo_black()
            .settings()
            .with_background(Background::Solid(blue));
        let feast = theme(parish, "Feast", solid.clone(), None);
        let old = theme(parish, "Old", solid, None);
        let archived = parish.slot.with(|storage| storage.archive_theme(old));
        let executor = parish.cx.foreground_executor().clone();
        executor
            .block_test(archived.expect("open"))
            .expect("archived");
        let kept = restored("Karaan", Requirement::Required, Some(old), told("Amen"));
        let added = vec![item(id, "Pahibalo", told("Amen")), kept];
        add_to_plan(parish, week.early, added, None);
        (week.early, feast, old)
    });
    let own = |page: &mut Opened<'_>| {
        let stored = content(page, plan);
        stored.sections.item(id).expect("item").theme()
    };
    open_early(&mut page);
    widen(&mut page);
    page.click("outline-item-Pahibalo");
    wait_cue(&mut page, 1);
    let first = revisions(&mut page, plan);
    assert!(page.present("item-theme-Follows the Mass Theme: Ordo Black"));
    page.click("item-theme");
    page.click("choice-0");
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, plan), first, "nothing was changed");

    // The Mass Theme, Ordo Black, Feast: the archived one is not offered here.
    page.click("item-theme");
    assert!(!page.present("choice-3"));
    page.click("choice-2");
    wait_saved(&mut page);
    assert_eq!(own(&mut page), Some(feast));
    assert_eq!(revisions(&mut page, plan), first + 1);
    assert!(page.present("item-theme-Its own Theme: Feast"));
    wait_for_selector(&mut page, "inspector-Theme-Feast \u{b7} item override");

    page.click("item-theme");
    page.click("choice-0");
    wait_saved(&mut page);
    assert_eq!(own(&mut page), None, "no Theme is copied onto it");
    assert_eq!(revisions(&mut page, plan), first + 2);
    undo(&mut page);
    wait_saved(&mut page);
    assert_eq!(own(&mut page), Some(feast));

    page.click("outline-item-Karaan");
    wait_cue(&mut page, 1);
    assert!(page.present("item-theme-Its own Theme: Old (archived)"));
    assert!(page.present("item-theme-note-Archived. It stays until another is chosen."));
    page.click("item-theme");
    assert!(page.present("choice-3"));
    page.press("escape");

    break_source(&mut page, Fault::DamagedTheme(old));
    let note = "item-theme-note-It can\u{2019}t be used, so Ordo Black is drawn.";
    wait_for_selector(&mut page, note);
    break_source(&mut page, Fault::LostTheme(old));
    let lost = "item-theme-Its own Theme: Theme that no longer exists";
    wait_for_selector(&mut page, lost);
    assert!(page.present(note));
    page.close();
}

/// The identity of the item called `title`.
fn id_of(page: &mut Opened<'_>, plan: MassPlanId, title: &str) -> MassItemId {
    let stored = content(page, plan);
    let mut items = stored
        .sections
        .sections()
        .iter()
        .flat_map(|held| held.items());
    let found = items.find(|item| item.title().for_operator() == title);
    found.expect("the item").id()
}

/// Where the keyboard is after **Fix pagination**, still in the planner.
#[track_caller]
fn assert_fixed_here(page: &mut Opened<'_>, slot: Slot) {
    wait_for_selector(page, FIX);
    page.click(FIX);
    wait_typing(page, |shell, cx| {
        let planner = shell.masses().read(cx).planner()?;
        planner.read(cx).editors.input_of(slot)
    });
}

#[gpui::test]
fn words_changed_for_this_mass_are_fixed_here_and_not_in_the_library(cx: &mut TestAppContext) {
    let lyrics = sung(FIVE_LINES, "Amen");
    let section = lyrics.sections[0].id;
    let (mut page, linked) = open(cx, "fix-changed", |parish| {
        let linked = linked_entries(parish);
        let song = library_song(parish, lyrics);
        add_to_plan(
            parish,
            linked.plan,
            vec![item(item_id(), "Awit", song)],
            None,
        );
        linked
    });
    open_early(&mut page);
    widen(&mut page);
    let [song, response, told] =
        ["Awit", "Tubag", "Pahibalo"].map(|title| id_of(&mut page, linked.plan, title));
    let routes = [
        ("Awit", Slot::Words(song, section)),
        (
            "Tubag",
            Slot::Exchange(response, linked.response.1, Part::Response),
        ),
        (
            "Pahibalo",
            Slot::Slide(told, SlideText::Body(linked.told.1)),
        ),
    ];
    for (title, slot) in routes {
        page.click(&format!("outline-item-{title}"));
        wait_cue(&mut page, 1);
        wait_for_selector(&mut page, "button-Customize for this Mass");
        page.click("button-Customize for this Mass");
        wait_saved(&mut page);
        page.click("cue-row-2");
        wait_cue(&mut page, 2);
        assert_fixed_here(&mut page, slot);
    }
    page.close();
}

#[gpui::test]
fn a_reference_a_header_or_a_footer_that_is_too_long_gets_the_keyboard(cx: &mut TestAppContext) {
    let long = LONG.repeat(5);
    let [song, reference, header, reading, footer, caption] = std::array::from_fn(|_| item_id());
    let sung_psalm = |header, reference: Option<&str>| ItemContent::Psalm {
        header,
        psalm: PsalmContent {
            reference: reference.map(str::to_owned),
            refrain: Some("Amen".to_owned()),
            verses: Vec::new(),
            projected: false,
        },
    };
    let slide = |header: Option<&str>, footer: Option<&str>| PresentationSlide {
        id: PresentationSlideId::from_entity(fresh_entity()),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: header.map(str::to_owned),
            body: "Kasal".to_owned(),
            footer: footer.map(str::to_owned),
        },
    };
    let slides = [slide(None, Some(&long)), slide(Some(&long), None)];
    let [foot, head] = [slides[0].id, slides[1].id];
    let one = |slide: &PresentationSlide| ItemContent::GeneralPresentation {
        context: None,
        source: EntrySource::Own(PresentationContent {
            slides: vec![slide.clone()],
            ..PresentationContent::default()
        }),
    };
    let added = vec![
        item(
            song,
            "Awit",
            ItemContent::Song(SongContent {
                moment: None,
                identification: Identification {
                    title: Some("Amen".to_owned()),
                    credits: Some(long.clone()),
                    ..Identification::default()
                },
                song: Some(ChosenSong::Own(sung("Amen", "Amen"))),
            }),
        ),
        item(
            reference,
            "Salmo",
            sung_psalm(HeaderChoice::Hide, Some(&long)),
        ),
        item(
            header,
            "Ulohan",
            sung_psalm(HeaderChoice::Own(long.clone()), None),
        ),
        item(
            reading,
            "Basa",
            ItemContent::Reading {
                role: None,
                own_exchanges: true,
                reading: ReadingContent {
                    title: Some("Pagbasa".to_owned()),
                    reference: Some(long.clone()),
                    ..ReadingContent::default()
                },
            },
        ),
        item(footer, "Ubos", one(&slides[0])),
        item(caption, "Ibabaw", one(&slides[1])),
    ];
    let (mut page, ()) = open(cx, "fix-chrome", |parish| {
        let week = week(parish);
        add_to_plan(parish, week.early, added, None);
    });
    open_early(&mut page);
    widen(&mut page);
    let routes = [
        ("Awit", Slot::SongCredits(song)),
        ("Salmo", Slot::Psalm(reference, PsalmText::Reference)),
        ("Ulohan", Slot::Header(header)),
        ("Basa", Slot::Reading(reading, ReadingText::Reference)),
        ("Ubos", Slot::Slide(footer, SlideText::Footer(foot))),
        ("Ibabaw", Slot::Slide(caption, SlideText::Header(head))),
    ];
    for (title, slot) in routes {
        page.click(&format!("outline-item-{title}"));
        wait_cue(&mut page, 1);
        assert_fixed_here(&mut page, slot);
    }
    page.close();
}

#[gpui::test]
fn a_section_sung_twice_is_fixed_from_where_it_is_sung_and_returned_to(cx: &mut TestAppContext) {
    let mut lyrics = sung(FIVE_LINES, "Amen");
    let refrain = lyrics.sections[0].id;
    let again = OccurrenceId::from_entity(fresh_entity());
    lyrics.sequence.push(OccurrenceDraft::new(again, refrain));
    let (mut page, plan) = open(cx, "fix-twice", |parish| {
        let week = week(parish);
        let song = library_song(parish, lyrics);
        add_to_plan(
            parish,
            week.early,
            vec![item(item_id(), "Awit", song)],
            None,
        );
        week.early
    });
    open_early(&mut page);
    let walked = walk(&mut page, "Awit");
    assert_frame(&walked, 3, "Dominus");
    page.click(FIX);
    assert_eq!(wait_lyrics(&mut page), (Some(refrain), 0));
    back_to(&mut page, plan);
    // The other place it is sung is Cue 2.
    assert_eq!(wait_cue(&mut page, 4).1, 4);
    page.close();
}

const READ_ONLY: &str = "This Mass is read-only, so its words can\u{2019}t be changed here.";

#[gpui::test]
fn a_past_mass_offers_neither(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "fix-past", |parish| {
        let feast = parish.celebration("Past Feast", "2026-10-21");
        let plan = parish.plan(&feast, at("07:00"));
        let song = library_song(parish, sung(FIVE_LINES, "Amen"));
        add_to_plan(parish, plan, vec![item(item_id(), "Awit", song)], None);
    });
    page.tab(1);
    page.click("mass-row-Past Feast-07:00");
    page.press("enter");
    page.click("outline-item-Awit");
    wait_cue(&mut page, 1);
    page.click(NEXT);
    wait_cue(&mut page, 2);
    assert_no_way(&mut page, READ_ONLY);
    assert!(page.present("item-theme-Follows the Mass Theme: Ordo Black"));
    assert!(!page.present("item-theme"));
    page.close();
}

#[gpui::test]
fn a_mass_archived_meanwhile_is_come_back_to_read_only(cx: &mut TestAppContext) {
    let (mut page, linked) = open(cx, "fix-archived-meanwhile", linked_entries);
    open_early(&mut page);
    second_cue(&mut page, "Tubag");
    wait_for_selector(&mut page, FIX);
    page.click(FIX);
    let archived = page.slot.archive(PlanRecord::Plan(linked.plan));
    let executor = page.vcx.foreground_executor().clone();
    executor.block_test(archived).expect("archived");
    page.reload();

    back_to(&mut page, linked.plan);
    wait_cue(&mut page, 2);
    assert_no_way(&mut page, READ_ONLY);
    assert!(!page.present("item-theme"));
    page.close();
}

#[gpui::test]
fn words_an_entry_no_longer_has_are_said_to_be_gone(cx: &mut TestAppContext) {
    let (mut page, linked) = open(cx, "fix-words-gone", linked_entries);
    open_early(&mut page);
    second_cue(&mut page, "Tubag");
    wait_for_selector(&mut page, FIX);
    page.click(FIX);
    let (entry, _) = linked.response;
    let browser = page
        .shell
        .read_with(page.vcx, |shell, _| shell.prayers().clone());
    browser.update(page.vcx, |browser, cx| {
        let gone = ExchangeId::from_entity(fresh_entity());
        browser.show_words(entry, EntryText::Response(gone), cx);
    });
    page.wait_toast("Those words aren\u{2019}t in the Library any more.");
    page.close();
}
