//! The rows of an item's Cues beside the Inspector that walks them: one
//! selection, whichever of the two moves it (T3.12b).

use domain::{
    identity::{OccurrenceId, SectionId},
    mass_planning::Identification,
    song_library::{ArrangementLyrics, OccurrenceDraft, SectionDraft},
};
use gpui::{FocusHandle, ScrollDelta, ScrollWheelEvent, point};

use super::*;
use crate::{library::binding::Input, masses::item_editors::PsalmText};

const TUDLING: &str = "inspector-private-Read without being shown-lihim tudling";

/// Room for a whole item.
fn widen(page: &mut Opened<'_>) {
    page.vcx.simulate_resize(size(px(1920.0), px(2400.0)));
    settle(page.vcx);
}

/// The row at `at` stands out, alone.
#[track_caller]
fn assert_row(page: &mut Opened<'_>, at: usize, count: usize) {
    assert!(page.present(&format!("cues-Selected {at} of {count}")));
    for row in 1..=count {
        let marked = page.present(&format!("selected-cue-row-{row}"));
        assert_eq!(marked, row == at, "row {row} with Cue {at} selected");
    }
}

fn input(page: &mut Opened<'_>, slot: Slot) -> Input {
    let masses = page.masses();
    let input = masses.read_with(page.vcx, |masses, cx| {
        let planner = masses.planner().expect("planner");
        planner.read(cx).editors.input_of(slot)
    });
    input.unwrap_or_else(|| panic!("{slot:?} is not drawn"))
}

fn focus(page: &mut Opened<'_>, slot: Slot) {
    let input = input(page, slot);
    page.vcx.update(|window, cx| input.focus(window, cx));
    settle(page.vcx);
}

fn list_focus(page: &mut Opened<'_>) -> FocusHandle {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, cx| {
        let planner = masses.planner().expect("planner");
        planner.read(cx).cue_list.focus().clone()
    })
}

#[track_caller]
fn top(page: &mut Opened<'_>) -> gpui::Pixels {
    page.vcx.debug_bounds("plan-middle").expect("drawn").top()
}

fn in_view(page: &mut Opened<'_>, at: usize) -> bool {
    let selector = format!("cue-row-{at}").leak();
    let pane = page.vcx.debug_bounds("plan-item-pane").expect("the pane");
    let row = page.vcx.debug_bounds(selector).expect("the row");
    row.top() >= pane.top() && row.bottom() <= pane.bottom()
}

/// Puts the keyboard on **Next Cue**.
#[track_caller]
fn reach_next(page: &mut Opened<'_>) {
    go_to_region(page, "Inspector");
    for _ in 0..6 {
        if focused_button(page).is_some() {
            break;
        }
        page.press("tab");
    }
    assert_eq!(focused_button(page), Some("Next Cue"));
}

fn undo(page: &mut Opened<'_>) {
    let masses = page.masses();
    page.vcx.update(|_, cx| {
        let planner = masses.read(cx).planner().cloned().expect("a planner");
        planner.update(cx, |planner, cx| planner.undo(cx));
    });
    settle(page.vcx);
}

/// A presentation of `count` Slides of one line.
fn many(count: usize) -> ItemContent {
    let slide = |n: usize| PresentationSlide {
        id: PresentationSlideId::from_entity(fresh_entity()),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: None,
            body: format!("Pahibalo {n}"),
            footer: None,
        },
    };
    ItemContent::GeneralPresentation {
        context: None,
        source: EntrySource::Own(PresentationContent {
            slides: (1..=count).map(slide).collect(),
            ..PresentationContent::default()
        }),
    }
}

/// A Song of this Mass alone: a refrain of two Slides, a verse, and the refrain
/// again. With its title it has six Cues.
fn refrain_twice() -> ItemContent {
    let section = || SectionId::from_entity(fresh_entity());
    let (refrain, verse) = (section(), section());
    let sung = |of| OccurrenceDraft::new(OccurrenceId::from_entity(fresh_entity()), of);
    ItemContent::Song(SongContent {
        moment: None,
        identification: Identification {
            title: Some("Hosana".to_owned()),
            ..Identification::default()
        },
        song: Some(ChosenSong::Own(ArrangementLyrics {
            sections: vec![
                SectionDraft::labeled(refrain, "Refrain", "Hosana\n\nSa kahitasan"),
                SectionDraft::labeled(verse, "Verse 1", "Bulahan siya"),
            ],
            sequence: vec![sung(refrain), sung(verse), sung(refrain)],
        })),
    })
}

#[gpui::test]
fn in_every_kind_of_item_a_row_and_the_inspector_select_the_same_cue(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "rows-kinds", every_kind);
    open_early(&mut page);
    widen(&mut page);
    let items = [
        ("lihim Awit", 3),
        ("lihim Salmo", 5),
        ("lihim Basa", 3),
        ("lihim Tubag", 2),
        ("lihim Hanay", 6),
        ("lihim Pahibalo", 1),
    ];
    for (title, count) in items {
        page.click(&format!("outline-item-{title}"));
        assert_eq!(wait_cue(&mut page, 1).1, count, "{title}");
        assert_row(&mut page, 1, count);
        for at in 2..=count {
            page.click(NEXT);
            wait_cue(&mut page, at);
            assert_row(&mut page, at, count);
        }
        for at in 1..=count {
            page.click(&format!("cue-row-{at}"));
            wait_cue(&mut page, at);
            assert_row(&mut page, at, count);
            assert!(page.present(&format!("inspector-position-Cue {at} of {count}")));
        }
    }
    // A checkpoint has one Cue and no rows.
    page.click("outline-item-lihim Undang");
    wait_cue(&mut page, 1);
    assert!(!page.present("cue-rows"));
    page.close();
}

#[gpui::test]
fn the_slides_drawn_in_an_editor_are_those_the_inspector_walks(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "rows-pictures", |parish| {
        let week = week(parish);
        let sung = song(&parish.slot, parish.cx.foreground_executor());
        let tall: Vec<String> = (0..90).map(|n| format!("Pulong{n} sa Ginoo.")).collect();
        let added = vec![
            item(item_id(), "Awit", sung),
            item(item_id(), "Kaugalingon", refrain_twice()),
            item(item_id(), "Tubag", prompted()),
            item(item_id(), "Pahibalo", many(3)),
            item(item_id(), "Taas", told(&tall.join(" "))),
        ];
        add_to_plan(parish, week.early, added, None);
    });
    open_early(&mut page);
    let masses = page.masses();
    for title in ["Awit", "Kaugalingon", "Tubag", "Pahibalo", "Taas"] {
        page.click(&format!("outline-item-{title}"));
        wait_cue(&mut page, 1);
        let mut last = None;
        let agree = (0..200).any(|_| {
            settle(page.vcx);
            let (drawn, walked) = masses.read_with(page.vcx, |masses, cx| {
                let planner = masses.planner().expect("planner").read(cx);
                let walked = planner.inspector.read(cx).bodies();
                (planner.editors.slide_bodies(), walked)
            });
            let agree = !walked.is_empty() && drawn == walked;
            last = Some((drawn, walked));
            if !agree {
                std::thread::sleep(Duration::from_millis(25));
            }
            agree
        });
        assert!(agree, "{title}: drawn and walked are {last:?}");
    }
    page.close();
}

#[gpui::test]
fn a_section_sung_twice_is_selected_where_it_is_sung(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "rows-song", |parish| {
        let week = week(parish);
        let added = vec![item(item_id(), "Awit", refrain_twice())];
        add_to_plan(parish, week.early, added, None);
    });
    open_early(&mut page);
    widen(&mut page);
    page.click("outline-item-Awit");
    assert_eq!(wait_cue(&mut page, 1).1, 6);

    // Its heading selects the first Cue of that occurrence.
    page.click("cue-group-3");
    wait_cue(&mut page, 5);
    assert_row(&mut page, 5, 6);
    page.click("cue-group-1");
    wait_cue(&mut page, 2);
    assert_row(&mut page, 2, 6);

    // The walk opens the closed occurrence it comes to.
    page.click("cue-toggle-3");
    assert!(!page.present("cue-row-5"));
    wait_cue(&mut page, 2);
    page.click("cue-row-4");
    wait_cue(&mut page, 4);
    assert!(!page.present("cue-row-5"));
    page.click(NEXT);
    wait_cue(&mut page, 5);
    assert_row(&mut page, 5, 6);

    // Closed, its heading stands for the Cue in it.
    page.click("button-Collapse all");
    assert!(!page.present("cue-row-2"));
    assert!(page.present("selected-cue-group-3"));
    assert!(!page.present("selected-cue-group-1"));
    page.click("button-Expand all");
    assert_row(&mut page, 5, 6);
    let list = list_focus(&mut page);
    page.vcx.update(|window, cx| window.focus(&list, cx));
    page.press("left");
    assert!(!page.present("cue-row-5"));
    assert!(page.present("cue-row-2"));
    page.press("right down");
    wait_cue(&mut page, 6);
    assert_row(&mut page, 6, 6);

    // The last row's button takes the selected occurrence away.
    page.click("button-Remove");
    let (at, ..) = wait_seen(&mut page, |(_, count, ..)| *count == 4);
    assert_eq!(at, 4);
    assert_row(&mut page, 4, 4);
    wait_saved(&mut page);
    undo(&mut page);
    let (at, ..) = wait_seen(&mut page, |(_, count, ..)| *count == 6);
    assert_eq!(at, 4);
    assert_row(&mut page, 4, 6);
    page.close();
}

#[gpui::test]
fn the_walk_brings_its_row_into_view_once_and_keeps_the_keyboard(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "rows-reveal", |parish| {
        let week = week(parish);
        let added = vec![item(item_id(), "Pahibalo", many(30))];
        add_to_plan(parish, week.early, added, None);
    });
    open_early(&mut page);
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    settle(page.vcx);
    page.click("outline-item-Pahibalo");
    wait_cue(&mut page, 1);
    assert!(!in_view(&mut page, 2), "the rows are below the editor");
    reach_next(&mut page);

    for at in 2..=4 {
        page.press("enter");
        wait_cue(&mut page, at);
        assert!(in_view(&mut page, at), "row {at}");
        assert_eq!(focused_button(&mut page), Some("Next Cue"));
    }

    // The operator scrolls away, and no later frame scrolls back.
    let before = top(&mut page);
    let pane = page.vcx.debug_bounds("plan-item-pane").expect("the pane");
    page.vcx.simulate_event(ScrollWheelEvent {
        position: point(pane.left() + px(4.0), pane.center().y),
        delta: ScrollDelta::Pixels(point(px(0.0), px(900.0))),
        ..Default::default()
    });
    settle(page.vcx);
    let away = top(&mut page);
    assert!(away > before, "the wheel scrolls the pane");
    assert!(!in_view(&mut page, 4));
    settle(page.vcx);
    assert_eq!(top(&mut page), away);

    page.press("enter");
    wait_cue(&mut page, 5);
    assert!(in_view(&mut page, 5));
    assert_eq!(focused_button(&mut page), Some("Next Cue"));
    page.close();
}

#[gpui::test]
fn typing_selects_the_cue_of_the_part_and_leaves_the_field_alone(cx: &mut TestAppContext) {
    let unread = item_id();
    let (mut page, items) = open(cx, "rows-typing", |parish| {
        let items = every_kind(parish);
        let ItemContent::Reading { mut reading, .. } = reading() else {
            panic!("not a Reading");
        };
        reading.text = None;
        let content = ItemContent::Reading {
            role: None,
            own_exchanges: true,
            reading,
        };
        let added = vec![item(unread, "Bag-o", content)];
        add_to_plan(parish, items.plan, added, None);
        items
    });
    let stored = content(&mut page, items.plan);
    let psalm = stored.sections.item(items.psalm).expect("the Psalm");
    let ItemContent::Psalm { psalm, .. } = psalm.content() else {
        panic!("not a Psalm");
    };
    let verse = Slot::Psalm(items.psalm, PsalmText::Verse(psalm.verses[1].id));
    open_early(&mut page);
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    settle(page.vcx);
    page.click("outline-item-lihim Salmo");
    wait_cue(&mut page, 1);

    focus(&mut page, verse);
    let before = top(&mut page);
    page.vcx.simulate_input("lihim");
    assert_eq!(wait_cue(&mut page, 4).2, "Wait");
    assert_eq!(top(&mut page), before, "the field stays where it is");
    let field = input(&mut page, verse);
    let held = page.vcx.update(|window, cx| field.is_focused(window, cx));
    assert!(held, "the field keeps the keyboard");

    // The refrain comes three times, and the one selected stays.
    widen(&mut page);
    page.click("cue-row-3");
    wait_cue(&mut page, 3);
    let refrain = Slot::Psalm(items.psalm, PsalmText::Refrain);
    retype(&mut page, refrain, "Ang Ginoo");
    let changed = wait_seen(&mut page, |(.., screen)| screen.contains("Ang Ginoo"));
    assert_eq!(changed.0, 3);
    wait_saved(&mut page);

    // The first words of a part select the Cue they make.
    page.click("outline-item-Bag-o");
    let (_, count, ..) = wait_cue(&mut page, 1);
    page.click(&format!("cue-row-{count}"));
    assert_eq!(wait_cue(&mut page, count).2, "Response");
    let passage = Slot::Reading(unread, ReadingText::Passage);
    retype(&mut page, passage, "lihim una");
    wait_seen(&mut page, |(at, count, kind, _)| {
        (*at, *count, *kind) == (2, 3, "Wait")
    });
    assert_row(&mut page, 2, 3);
    page.close();
}

#[gpui::test]
fn a_row_chosen_while_the_inspector_is_closed_is_what_it_opens_on(cx: &mut TestAppContext) {
    let (mut page, items) = open(cx, "rows-closed", every_kind);
    open_early(&mut page);
    page.click("outline-item-lihim Basa");
    wait_cue(&mut page, 1);
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    let shell = page.shell.clone();
    shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);
    assert!(!page.present("plan-inspector"));

    // The list is one Tab stop after the fields, and the arrows walk it.
    let list = list_focus(&mut page);
    focus(
        &mut page,
        Slot::Reading(items.reading, ReadingText::Passage),
    );
    let reached = (0..40).any(|_| {
        page.press("tab");
        page.vcx.update(|window, _| list.is_focused(window))
    });
    assert!(reached, "Tab never came to the rows");
    assert!(in_view(&mut page, 1));
    page.press("down");
    wait_cue(&mut page, 2);
    assert!(in_view(&mut page, 2));
    page.press("end");
    wait_cue(&mut page, 3);
    page.press("up");
    wait_cue(&mut page, 2);
    assert_row(&mut page, 2, 3);
    assert!(page.vcx.update(|window, _| list.is_focused(window)));

    page.click("plan-open-Inspector");
    wait_for_selector(&mut page, "inspector-position-Cue 2 of 3");
    wait_for_selector(&mut page, TUDLING);
    page.close();
}

#[gpui::test]
fn a_change_made_elsewhere_keeps_the_item_and_its_cue(cx: &mut TestAppContext) {
    let (mut page, items) = open(cx, "rows-elsewhere", every_kind);
    open_early(&mut page);
    widen(&mut page);
    page.click("outline-item-lihim Basa");
    wait_cue(&mut page, 1);
    page.click("cue-row-2");
    wait_cue(&mut page, 2);

    let mut other = content(&mut page, items.plan);
    let section = other.sections.sections()[0].id();
    let added = item(item_id(), "Una", told("Una"));
    other.sections.add_item(section, 0, added).expect("added");
    save_elsewhere(&mut page, items.plan, other);
    wait_for_selector(&mut page, "outline-item-Una");

    assert_eq!(wait_cue(&mut page, 2).2, "Wait");
    assert_row(&mut page, 2, 3);
    assert!(page.present(TUDLING));
    page.close();
}
