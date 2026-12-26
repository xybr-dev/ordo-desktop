//! The middle pane's editor of the selected item (T3.9c): what each change
//! stores, what the pane says, and that words typed are never lost.

use domain::{
    identity::{ExchangeId, MassItemId, MassPlanId, ResponseEntryId, RevisionId},
    mass_planning::{
        ConditionalRule, EntrySource, Evaluation, Inclusion, ItemContent, LinkedEntry,
        LiturgicalDay, Outcome, Override, PlanItem, PlanItemParts, PsalmContent, ReadingContent,
        ReadingExchanges, ReadingRole, Reason, Requirement, RuleMode,
    },
    private_text::PrivateText,
    projected_header::HeaderChoice,
    reusable_content::{
        Exchange, LiturgicalRole, Prompt, PromptSpeaker, Response, ResponseContent, ResponseSpeaker,
    },
};
use gpui::{ClipboardItem, TestAppContext, px, size};
use storage::{MassPlanContent, ResponseEntryContent};
use ui::environment::{EnvironmentChange, InterfaceScale};

mod presentations;
mod songs;

use super::{
    forms::{surface, typed, wait_for},
    planner::{
        add_to_plan, content, linked, open_early, opened, revisions, wait_presenting, wait_quit,
        wait_saved,
    },
    *,
};
use crate::{
    library::binding::Input,
    masses::{
        editing::StructureEditor as _,
        item_editors::{Part, PsalmText, ReadingText, Slot},
    },
    shell::{SAVE_GUARD_TITLE, rail::Destination},
    songs::choirs::tests::click,
};

const AMEN: &str = "outline-item-Amen";
const SONG: &str = "outline-item-Entrance Song";
const READING: &str = "outline-item-First reading";
const HOLD: &str = "outline-item-Sprinkling";
const BLACKOUT: &str = "outline-item-Pause";
const OPTIONAL: &str = "outline-item-Extra reading";

/// The kind line of [`first_reading`] and [`written_reading`].
const KIND: &str = "item-kind-Reading \u{b7} First Reading \u{b7} Required";

fn item_of(title: &str, requirement: Requirement, content: ItemContent) -> PlanItem {
    let automatic = match &requirement {
        Requirement::Conditional(_) => Evaluation {
            outcome: Outcome::Unresolved,
            reason: Reason::Missing {
                day: true,
                season: false,
            },
        },
        _ => Evaluation {
            outcome: Outcome::Included,
            reason: Reason::Unconditional,
        },
    };
    PlanItem::restore(PlanItemParts {
        id: MassItemId::from_entity(fresh_entity()),
        title: PrivateText::from(title),
        own_title: false,
        needs_review: matches!(content, ItemContent::Reading { .. }),
        requirement,
        inclusion: Inclusion::new(automatic),
        theme: None,
        content,
    })
    .expect("item")
}

/// A Reading slot's item, carried over and so marked for review.
fn first_reading() -> PlanItem {
    let content = ItemContent::Reading {
        role: Some(ReadingRole::FirstReading),
        own_exchanges: false,
        reading: ReadingContent::default(),
    };
    item_of("First reading", Requirement::Required, content)
}

fn exchange(number: usize) -> Exchange {
    Exchange {
        id: ExchangeId::from_entity(fresh_entity()),
        prompt: Some(Prompt {
            speaker: PromptSpeaker::Lector,
            text: format!("Who asks {number}").into(),
        }),
        response: Response {
            speaker: ResponseSpeaker::All,
            text: format!("Answer {number}"),
        },
    }
}

/// A passage of many short lines and no blank one.
fn long_passage() -> String {
    "A line of the passage\n".repeat(40)
}

/// [`first_reading`] with every text written, far taller than the pane.
fn written_reading() -> PlanItem {
    let reading = ReadingContent {
        title: Some("The first".to_owned()),
        reference: Some("Isa 2:1".to_owned()),
        text: Some(long_passage().into()),
        projected: false,
        acclamation: Some(Response {
            speaker: ResponseSpeaker::All,
            text: "Thanks be to God.".to_owned(),
        }),
        exchanges: ReadingExchanges {
            opening: vec![exchange(1), exchange(2)],
            closing: vec![exchange(3), exchange(4)],
        },
    };
    let content = ItemContent::Reading {
        role: Some(ReadingRole::FirstReading),
        own_exchanges: false,
        reading,
    };
    item_of("First reading", Requirement::Required, content)
}

/// [`linked`], the 06:00 Mass also holding [`written_reading`].
fn written(parish: &mut Parish<'_>) -> Week {
    let week = linked(parish);
    add_to_plan(parish, week.early, vec![written_reading()], None);
    week
}

/// [`linked`], the 06:00 Mass also holding a Reading, a Hold that depends on
/// the day, a Blackout and an optional Reading.
fn editing(parish: &mut Parish<'_>) -> Week {
    let week = linked(parish);
    let rule = ConditionalRule::new(RuleMode::IncludeOnlyOn, [LiturgicalDay::Solemnity], []);
    let items = vec![
        first_reading(),
        item_of(
            "Sprinkling",
            Requirement::Conditional(rule.expect("rule")),
            ItemContent::Hold,
        ),
        item_of("Pause", Requirement::Always, ItemContent::Blackout),
        item_of(
            "Extra reading",
            Requirement::Optional,
            ItemContent::Reading {
                role: None,
                own_exchanges: false,
                reading: ReadingContent {
                    title: Some("Extra".to_owned()),
                    ..ReadingContent::default()
                },
            },
        ),
    ];
    add_to_plan(parish, week.early, items, None);
    week
}

/// The item called `title` in the stored plan.
#[track_caller]
fn item(page: &mut Opened<'_>, plan: MassPlanId, title: &str) -> PlanItem {
    let stored = content(page, plan);
    let mut items = stored.sections.sections().iter().flat_map(|at| at.items());
    let found = items.find(|item| item.title().for_operator() == title);
    found.cloned().unwrap_or_else(|| panic!("no item {title}"))
}

fn reading_in(stored: &MassPlanContent, id: MassItemId) -> ReadingContent {
    match stored.sections.item(id).expect("item").content() {
        ItemContent::Reading { reading, .. } => reading.clone(),
        other => panic!("not a Reading: {other:?}"),
    }
}

/// Waits until what is stored satisfies `done`.
#[track_caller]
fn wait_stored(
    page: &mut Opened<'_>,
    plan: MassPlanId,
    done: impl Fn(&MassPlanContent) -> bool,
) -> MassPlanContent {
    for _ in 0..200 {
        page.vcx.executor().advance_clock(Duration::from_millis(60));
        page.vcx.run_until_parked();
        let stored = content(page, plan);
        if done(&stored) {
            settle(page.vcx);
            return stored;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never stored; toasts: {:?}", page.toasts());
}

fn drawn(page: &mut Opened<'_>, slot: Slot) -> Option<Input> {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, cx| {
        let planner = masses.planner().expect("planner");
        planner.read(cx).editors.input_of(slot)
    })
}

#[track_caller]
fn input(page: &mut Opened<'_>, slot: Slot) -> Input {
    drawn(page, slot).unwrap_or_else(|| panic!("{slot:?} is not drawn"))
}

#[track_caller]
fn focus(page: &mut Opened<'_>, slot: Slot) {
    let input = input(page, slot);
    page.vcx.update(|window, cx| input.focus(window, cx));
    settle(page.vcx);
}

#[track_caller]
fn holds_keyboard(page: &mut Opened<'_>, slot: Slot) -> bool {
    let input = input(page, slot);
    page.vcx.update(|window, cx| input.is_focused(window, cx))
}

/// Replaces what the input of `slot` holds by typing.
#[track_caller]
fn retype(page: &mut Opened<'_>, slot: Slot, text: &str) {
    focus(page, slot);
    page.press("ctrl-a");
    typed(page, text);
}

fn paste(page: &mut Opened<'_>, text: &str) {
    let text = ClipboardItem::new_string(text.to_owned());
    page.vcx.write_to_clipboard(text);
    page.press("ctrl-v");
}

#[track_caller]
fn shows(page: &mut Opened<'_>, slot: Slot, expected: &str) {
    let input = input(page, slot);
    let value = page.vcx.update(|_, cx| input.value(cx));
    assert_eq!(value.as_ref(), expected);
}

/// How far down the middle pane its content starts.
#[track_caller]
fn top(page: &mut Opened<'_>) -> gpui::Pixels {
    page.vcx.debug_bounds("plan-middle").expect("drawn").top()
}

/// Presses `key` and checks that the middle pane scrolled.
#[track_caller]
fn scrolls(page: &mut Opened<'_>, key: &str) {
    let before = top(page);
    page.press(key);
    assert_ne!(top(page), before, "{key}");
}

#[track_caller]
fn in_view(page: &mut Opened<'_>, selector: &'static str) {
    let pane = page.vcx.debug_bounds("plan-item-pane").expect("the pane");
    let part = page.vcx.debug_bounds(selector).expect(selector);
    assert!(
        part.top() >= pane.top() && part.bottom() <= pane.bottom(),
        "{selector} is out of view: {part:?} in {pane:?}"
    );
}

#[gpui::test]
fn a_name_is_stored_as_typed_and_one_undo_takes_it_back(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-name", editing);
    let pause = item(&mut page, week.early, "Pause").id();
    let first = revisions(&mut page, week.early);
    open_early(&mut page);
    page.click(BLACKOUT);
    assert!(page.present(
        "item-shows-The congregation sees a black screen until you take Preview live with \
         Space or B."
    ));

    retype(&mut page, Slot::Name(pause), "Quiet  time");
    wait_saved(&mut page);
    let stored = content(&mut page, week.early);
    let name = stored.sections.item(pause).expect("item").title();
    assert_eq!(name.for_operator(), "Quiet  time");
    assert_eq!(revisions(&mut page, week.early), first + 1);

    page.click(SONG);
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, |stored| {
        let item = stored.sections.item(pause).expect("item");
        item.title().for_operator() == "Pause"
    });
    page.click(BLACKOUT);
    shows(&mut page, Slot::Name(pause), "Pause");
    page.close();
}

#[gpui::test]
fn a_blank_name_says_why_and_is_not_stored(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-blank", editing);
    let pause = item(&mut page, week.early, "Pause").id();
    open_early(&mut page);
    page.click(BLACKOUT);

    focus(&mut page, Slot::Name(pause));
    page.press("ctrl-a");
    page.press("backspace");
    assert!(page.present("item-name-refused"));
    shows(&mut page, Slot::Name(pause), "");

    page.click(SONG);
    page.click(BLACKOUT);
    assert!(!page.present("item-name-refused"));
    shows(&mut page, Slot::Name(pause), "Pause");
    assert_eq!(item(&mut page, week.early, "Pause").id(), pause);
    page.close();
}

#[gpui::test]
fn words_typed_are_kept_when_another_item_is_selected(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-switch", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let pause = item(&mut page, week.early, "Pause").id();
    let passage = Slot::Reading(reading, ReadingText::Passage);
    open_early(&mut page);

    page.click(READING);
    retype(&mut page, passage, "A voice says");
    page.click(BLACKOUT);
    retype(&mut page, Slot::Name(pause), "Silence");
    page.click(READING);

    wait_stored(&mut page, week.early, |stored| {
        let text = reading_in(stored, reading).text;
        let name = stored.sections.item(pause).expect("item").title();
        text == Some(PrivateText::from("A voice says")) && name.for_operator() == "Silence"
    });
    shows(&mut page, passage, "A voice says");
    page.close();
}

#[gpui::test]
fn mark_as_reviewed_clears_the_mark_and_undo_puts_it_back(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-review", editing);
    let amen = item(&mut page, week.early, "Amen").id();
    let marked =
        move |stored: &MassPlanContent| stored.sections.item(amen).expect("item").needs_review();
    open_early(&mut page);
    page.click(AMEN);
    assert!(page.present("item-review"));

    page.click("button-Mark as reviewed");
    wait_stored(&mut page, week.early, |stored| !marked(stored));
    assert!(!page.present("item-review"));

    wait_saved(&mut page);
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, marked);
    assert!(page.present("item-review"));
    page.close();
}

#[gpui::test]
fn a_rules_answer_is_overridden_and_given_back(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-rule", editing);
    let hold = item(&mut page, week.early, "Sprinkling").id();
    let chosen = move |stored: &MassPlanContent| {
        let item = stored.sections.item(hold).expect("item");
        item.inclusion().operator()
    };
    let rule = "item-rule-The rule says Unresolved: this Celebration has no day the rule needs.";
    open_early(&mut page);
    page.click(HOLD);
    assert!(page.present("item-kind-Hold \u{b7} Conditional"));
    assert!(page.present("item-shows-Whether it is in this Mass is not decided yet."));
    assert!(page.present(rule));
    assert!(!page.present("button-Follow the rule"));

    page.click("item-Include");
    wait_stored(&mut page, week.early, |stored| {
        chosen(stored) == Some(Override::Include)
    });
    assert!(page.present(rule), "the rule's own answer is still said");
    assert!(page.present(
        "item-shows-The congregation sees a black screen. The next Cue then goes live as usual."
    ));

    wait_saved(&mut page);
    page.click("button-Follow the rule");
    wait_stored(&mut page, week.early, |stored| chosen(stored).is_none());
    assert!(!page.present("button-Follow the rule"));
    page.close();
}

#[gpui::test]
fn each_text_of_a_reading_is_stored_as_typed(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-reading", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let before = content(&mut page, week.early);
    let amen = item(&mut page, week.early, "Amen");
    let slot = |text| Slot::Reading(reading, text);
    open_early(&mut page);
    page.click(READING);
    assert!(page.present("item-kind-Reading \u{b7} First Reading \u{b7} Required"));
    assert!(page.present("item-review"));

    retype(&mut page, slot(ReadingText::Title), "  The Word ");
    retype(&mut page, slot(ReadingText::Reference), "Isa 25:6-9");
    retype(
        &mut page,
        slot(ReadingText::Acclamation),
        "Thanks be to God.",
    );
    focus(&mut page, slot(ReadingText::Passage));
    let passage = "On that day\n\n\nThe Lord will  \n";
    paste(&mut page, passage);
    wait_saved(&mut page);

    let stored = content(&mut page, week.early);
    let held = reading_in(&stored, reading);
    assert_eq!(held.title.as_deref(), Some("  The Word "));
    assert_eq!(held.reference.as_deref(), Some("Isa 25:6-9"));
    let said = held.acclamation.map(|said| said.text);
    assert_eq!(said.as_deref(), Some("Thanks be to God."));
    assert_eq!(held.text, Some(PrivateText::from(passage)));
    assert!(!held.projected);
    // A changed Reading no longer needs review (Decision 259).
    assert!(!page.present("item-review"));
    // The item bound to a Library entry is as it was.
    assert_eq!(stored.sections.item(amen.id()), Some(&amen));
    assert_eq!(stored.bindings, before.bindings);

    // The passage was one step of Undo.
    page.click(SONG);
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, |stored| {
        reading_in(stored, reading).text.is_none()
    });
    page.click(READING);
    shows(&mut page, slot(ReadingText::Passage), "");
    shows(&mut page, slot(ReadingText::Title), "  The Word ");
    page.close();
}

#[gpui::test]
fn a_passage_pasted_with_windows_line_ends_is_stored_as_shown_and_makes_two_slides(
    cx: &mut TestAppContext,
) {
    let (mut page, week) = open(cx, "item-crlf", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let passage = Slot::Reading(reading, ReadingText::Passage);
    open_early(&mut page);
    page.click(READING);

    focus(&mut page, passage);
    paste(&mut page, "Ave\r\nMaria\r\n\r\nGratia");
    wait_saved(&mut page);
    let text = reading_in(&content(&mut page, week.early), reading).text;
    let text = text.expect("a passage");
    shows(&mut page, passage, text.for_operator());
    assert_eq!(domain::pagination::slides(text.for_operator()).len(), 2);

    page.click("reading-project");
    wait_for(
        &mut page,
        "reading-shows-The congregation sees the passage, as 2 Slides.",
    );
    wait_stored(&mut page, week.early, |stored| {
        reading_in(stored, reading).projected
    });
    page.close();
}

#[gpui::test]
fn exchanges_are_added_moved_removed_and_brought_back(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-exchanges", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let opening = move |stored: &MassPlanContent| reading_in(stored, reading).exchanges.opening;
    let asked = |stored: &MassPlanContent| {
        let held = opening(stored).into_iter();
        held.map(|held| {
            held.prompt
                .map(|prompt| prompt.text.for_operator().to_owned())
        })
        .collect::<Vec<_>>()
    };
    let words = |text: &str| Some(text.to_owned());
    open_early(&mut page);
    // Tall enough that both rows are on the window, where a click lands.
    page.vcx.simulate_resize(size(px(1920.0), px(2400.0)));
    page.click(READING);

    // A new exchange takes the keyboard to its prompt.
    page.click("button-Add opening exchange");
    typed(&mut page, "Priest says");
    let stored = wait_stored(&mut page, week.early, |stored| {
        asked(stored) == [words("Priest says")]
    });
    let first = opening(&stored)[0].id;
    retype(
        &mut page,
        Slot::Exchange(reading, first, Part::Response),
        "All answer",
    );

    // Who says a prompt is kept from before it has words.
    page.click("button-Add opening exchange");
    page.click("opening-prompt-role-2");
    page.click("choice-2");
    let stored = wait_stored(&mut page, week.early, |stored| opening(stored).len() == 2);
    let second = opening(&stored)[1].id;
    retype(
        &mut page,
        Slot::Exchange(reading, second, Part::Prompt),
        "Again",
    );
    let stored = wait_stored(&mut page, week.early, |stored| {
        asked(stored) == [words("Priest says"), words("Again")]
    });
    let speaker = opening(&stored)[1]
        .prompt
        .as_ref()
        .map(|prompt| prompt.speaker);
    assert_eq!(speaker, Some(PromptSpeaker::Lector));
    assert_eq!(opening(&stored)[0].response.text, "All answer");

    // Buttons are found by their label: the last row's is the one found.
    wait_saved(&mut page);
    page.click("button-Move up");
    wait_stored(&mut page, week.early, |stored| {
        asked(stored) == [words("Again"), words("Priest says")]
    });
    wait_saved(&mut page);
    page.click("button-Remove");
    page.wait_toast("Removed opening exchange 2.");
    wait_stored(&mut page, week.early, |stored| {
        asked(stored) == [words("Again")]
    });
    page.click("button-Undo");
    wait_stored(&mut page, week.early, |stored| {
        asked(stored) == [words("Again"), words("Priest says")]
    });
    page.close();
}

#[gpui::test]
fn a_past_mass_shows_its_items_without_fields_until_edit_past_plan(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "item-past", |parish| {
        let feast = parish.celebration("Past Feast", "2026-10-21");
        let plan = parish.plan(&feast, at("07:00"));
        add_to_plan(parish, plan, vec![written_reading()], None);
    });
    page.tab(1);
    page.click("mass-row-Past Feast-07:00");
    page.press("enter");
    let plan = opened(&mut page).expect("open");
    let reading = item(&mut page, plan, "First reading").id();
    let title = Slot::Reading(reading, ReadingText::Title);
    page.click(READING);

    assert!(page.present("item-review"));
    assert!(!page.present("button-Mark as reviewed"));
    assert!(!page.present("reading-project"));
    assert!(!page.present("button-Add opening exchange"));
    assert!(drawn(&mut page, Slot::Name(reading)).is_none());
    assert!(drawn(&mut page, title).is_none());

    // Its words are shown, and neither typing nor Delete changes them.
    let passage = format!("item-shown-{}", long_passage());
    for shown in [
        "item-shown-The first",
        "item-shown-Isa 2:1",
        "item-shown-Thanks be to God.",
        "item-shown-Who asks 1",
        "item-shown-Answer 4",
        &passage,
    ] {
        assert!(page.present(shown), "{shown}");
    }
    let before = content(&mut page, plan);
    let saved = revisions(&mut page, plan);
    page.press("delete");
    page.click(KIND);
    scrolls(&mut page, "pagedown");
    typed(&mut page, "zz");
    page.press("delete");
    page.press("backspace");
    page.press("home");
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    settle(page.vcx);
    assert_eq!(content(&mut page, plan), before);
    assert_eq!(revisions(&mut page, plan), saved);

    page.click("button-Edit past plan");
    page.click(READING);
    retype(&mut page, title, "Corrected");
    wait_stored(&mut page, plan, |stored| {
        reading_in(stored, reading).title.as_deref() == Some("Corrected")
    });
    page.close();
}

#[gpui::test]
fn a_new_reading_is_filled_by_keyboard_at_200_per_cent(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-keys", editing);
    open_early(&mut page);
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    let shell = page.shell.clone();
    shell.update(page.vcx, |shell, cx| {
        let scale = EnvironmentChange::SetScale(InterfaceScale::Percent200);
        shell.change_from_settings(scale, cx);
    });
    settle(page.vcx);
    page.click("plan-open-Outline");
    page.click("button-Add");
    page.click("choice-1");
    wait_stored(&mut page, week.early, |stored| {
        let mut items = stored.sections.sections().iter().flat_map(|at| at.items());
        items.any(|item| item.title().for_operator() == "Reading")
    });
    let new = item(&mut page, week.early, "Reading").id();

    // The keyboard is in the new item's name, selected to be typed over.
    assert!(holds_keyboard(&mut page, Slot::Name(new)));
    typed(&mut page, "Gospel");
    page.press("tab");
    page.press("tab");
    assert!(holds_keyboard(
        &mut page,
        Slot::Reading(new, ReadingText::Title)
    ));
    typed(&mut page, "Good news");
    page.press("tab");
    typed(&mut page, "Jn 1:1");
    page.press("tab");
    typed(&mut page, "Glory to you");
    page.press("tab");
    typed(&mut page, "In the beginning");

    wait_saved(&mut page);
    let stored = content(&mut page, week.early);
    let item = stored.sections.item(new).expect("item");
    assert_eq!(item.title().for_operator(), "Gospel");
    let held = reading_in(&stored, new);
    assert_eq!(held.title.as_deref(), Some("Good news"));
    assert_eq!(held.reference.as_deref(), Some("Jn 1:1"));
    let said = held.acclamation.map(|said| said.text);
    assert_eq!(said.as_deref(), Some("Glory to you"));
    assert_eq!(held.text, Some(PrivateText::from("In the beginning")));
    page.close();
}

#[gpui::test]
fn a_failed_save_and_back_keep_the_words_typed(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-failed", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let passage = Slot::Reading(reading, ReadingText::Passage);
    open_early(&mut page);
    page.click(READING);
    page.source.fail_writes.set(true);
    retype(&mut page, passage, "Kept");
    // Past the pause after which typing is saved.
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    wait_for(&mut page, "plan-save-state-Couldn't save");

    page.click(SONG);
    page.click(READING);
    shows(&mut page, passage, "Kept");
    page.click("masses-plan-back");
    assert_eq!(surface(&mut page).as_deref(), Some(SAVE_GUARD_TITLE));
    page.click("button-Keep editing");
    shows(&mut page, passage, "Kept");

    page.source.fail_writes.set(false);
    page.click("plan-retry");
    wait_saved(&mut page);
    let text = reading_in(&content(&mut page, week.early), reading).text;
    assert_eq!(text, Some(PrivateText::from("Kept")));

    retype(
        &mut page,
        Slot::Reading(reading, ReadingText::Reference),
        "Ref",
    );
    page.click("masses-plan-back");
    wait_stored(&mut page, week.early, |stored| {
        reading_in(stored, reading).reference.as_deref() == Some("Ref")
    });
    assert_eq!(opened(&mut page), None);
    page.close();
}

#[gpui::test]
fn a_reading_says_what_the_congregation_sees(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-sees", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    open_early(&mut page);
    page.click(READING);
    assert!(page.present(
        "reading-shows-Nothing can be shown while the passage is read: add a title or a reference."
    ));

    retype(
        &mut page,
        Slot::Reading(reading, ReadingText::Reference),
        "Isa",
    );
    assert!(page.present(
        "reading-shows-The congregation sees only the reference while the passage is read."
    ));
    retype(
        &mut page,
        Slot::Reading(reading, ReadingText::Title),
        "Word",
    );
    assert!(
        page.present(
            "reading-shows-The congregation sees only the title while the passage is read."
        )
    );
    page.click("reading-project");
    assert!(page.present("reading-shows-There is no passage to project yet."));
    page.close();
}

#[gpui::test]
fn a_tall_passage_without_a_blank_line_makes_several_slides(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-tall", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    open_early(&mut page);
    page.vcx.simulate_resize(size(px(1920.0), px(2000.0)));
    page.click(READING);
    focus(&mut page, Slot::Reading(reading, ReadingText::Passage));
    paste(
        &mut page,
        &"All the people answered and said Amen. ".repeat(100),
    );
    wait_saved(&mut page);
    page.click("reading-project");

    let several = |page: &mut Opened<'_>| {
        (2..100).any(|count| {
            page.present(&format!(
                "reading-shows-The congregation sees the passage, as {count} Slides."
            ))
        })
    };
    for _ in 0..200 {
        page.vcx.run_until_parked();
        if several(&mut page) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(several(&mut page));
    page.close();
}

#[gpui::test]
fn an_optional_item_is_omitted_put_back_undone_and_redone(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-optional", editing);
    let extra = item(&mut page, week.early, "Extra reading").id();
    let chosen = move |stored: &MassPlanContent| {
        let item = stored.sections.item(extra).expect("item");
        item.inclusion().operator()
    };
    let title = "reading-shows-The congregation sees only the title while the passage is read.";
    let omitted =
        "reading-shows-It is left out of this Mass, so the congregation sees nothing of it.";
    open_early(&mut page);
    page.click(OPTIONAL);
    assert!(page.present("item-rule-It is in the Mass unless you omit it."));
    assert!(page.present(title));
    assert!(!page.present("button-Use the default"));

    page.click("item-Omit");
    wait_stored(&mut page, week.early, |stored| {
        chosen(stored) == Some(Override::Omit)
    });
    assert!(page.present(omitted));

    wait_saved(&mut page);
    page.click("button-Use the default");
    wait_stored(&mut page, week.early, |stored| chosen(stored).is_none());
    assert!(page.present(title));

    wait_saved(&mut page);
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, |stored| {
        chosen(stored) == Some(Override::Omit)
    });
    wait_saved(&mut page);
    page.press("ctrl-y");
    wait_stored(&mut page, week.early, |stored| chosen(stored).is_none());
    page.close();
}

#[gpui::test]
fn closing_exchanges_take_a_speaker_and_move_down(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-closing", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let exchanges = move |stored: &MassPlanContent| reading_in(stored, reading).exchanges;
    open_early(&mut page);
    page.vcx.simulate_resize(size(px(1920.0), px(2400.0)));
    page.click(READING);

    page.click("button-Add closing exchange");
    typed(&mut page, "First asked");
    let stored = wait_stored(&mut page, week.early, |stored| {
        let held = exchanges(stored).closing;
        held.iter().any(|held| held.prompt.is_some())
    });
    let first = exchanges(&stored).closing[0].id;
    page.click("closing-response-role-1");
    page.click("choice-1");
    wait_stored(&mut page, week.early, |stored| {
        exchanges(stored).closing[0].response.speaker == ResponseSpeaker::Choir
    });
    page.click("button-Add closing exchange");
    typed(&mut page, "Then asked");
    let stored = wait_stored(&mut page, week.early, |stored| {
        let held = exchanges(stored).closing;
        held.len() == 2 && held[1].prompt.is_some()
    });
    let second = exchanges(&stored).closing[1].id;

    // Back from the first prompt: its speaker, Remove, then Move down.
    wait_saved(&mut page);
    focus(&mut page, Slot::Exchange(reading, first, Part::Prompt));
    page.press("shift-tab shift-tab shift-tab enter");
    let stored = wait_stored(&mut page, week.early, |stored| {
        exchanges(stored).closing[0].id == second
    });
    assert_eq!(exchanges(&stored).closing[1].id, first);
    assert!(exchanges(&stored).opening.is_empty());
    page.close();
}

#[gpui::test]
fn undo_and_a_save_on_its_way_keep_the_field_and_the_plan_together(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-flight", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let passage = Slot::Reading(reading, ReadingText::Passage);
    open_early(&mut page);
    page.click(READING);

    // Undo while what was typed is not saved yet.
    focus(&mut page, passage);
    typed(&mut page, "Too soon");
    let masses = page.masses();
    page.vcx.update(|_, cx| {
        let planner = masses.read(cx).planner().cloned().expect("a planner");
        planner.update(cx, |planner, cx| planner.undo(cx));
    });
    wait_saved(&mut page);
    shows(&mut page, passage, "");
    assert!(
        reading_in(&content(&mut page, week.early), reading)
            .text
            .is_none()
    );

    // Typing while the save of the words before is on its way.
    let gate = page.source.hold_writes();
    retype(&mut page, passage, "One");
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    settle(page.vcx);
    typed(&mut page, " two");
    drop(gate);
    wait_stored(&mut page, week.early, |stored| {
        reading_in(stored, reading).text == Some(PrivateText::from("One two"))
    });
    shows(&mut page, passage, "One two");
    page.close();
}

#[gpui::test]
fn a_mass_saved_elsewhere_keeps_the_typed_words_on_screen(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-conflict", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let passage = Slot::Reading(reading, ReadingText::Passage);
    open_early(&mut page);
    page.click(READING);
    let mut other = content(&mut page, week.early);
    other.details.presider = Some("Fr. Elsewhere".to_owned());
    let read = page.slot.with(|storage| storage.mass_plan(week.early));
    let read = page
        .vcx
        .foreground_executor()
        .block_test(read.expect("open"));
    let parent = read.expect("plan").plan.revision();
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = page
        .slot
        .with(|storage| storage.save_mass_plan(week.early, other.clone(), session, parent));
    let saved = page
        .vcx
        .foreground_executor()
        .block_test(saved.expect("open"));
    saved.expect("saved");

    focus(&mut page, passage);
    typed(&mut page, "Mine");
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    wait_for(&mut page, "plan-conflict");
    shows(&mut page, passage, "Mine");
    page.click("masses-plan-back");
    assert_eq!(surface(&mut page).as_deref(), Some(SAVE_GUARD_TITLE));
    page.click("button-Keep editing");
    shows(&mut page, passage, "Mine");
    assert_eq!(content(&mut page, week.early), other);

    page.click("button-Reload Mass");
    page.click(READING);
    shows(&mut page, passage, "");
    page.close();
}

#[gpui::test]
fn present_writes_words_just_typed(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-present", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let shell = page.shell.clone();
    open_early(&mut page);
    page.click(READING);
    focus(&mut page, Slot::Reading(reading, ReadingText::Passage));
    typed(&mut page, "Now");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    wait_stored(&mut page, week.early, |stored| {
        reading_in(stored, reading).text == Some(PrivateText::from("Now"))
    });
    wait_presenting(&mut page);
    page.close();
}

#[gpui::test]
fn quit_writes_words_just_typed(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-quit", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let shell = page.shell.clone();
    open_early(&mut page);
    page.click(READING);
    focus(&mut page, Slot::Reading(reading, ReadingText::Passage));
    typed(&mut page, "Last");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    click(page.vcx, "button-Quit");
    wait_quit(&mut page);
    let text = reading_in(&content(&mut page, week.early), reading).text;
    assert_eq!(text, Some(PrivateText::from("Last")));
    page.close();
}

#[gpui::test]
fn removing_the_item_typed_in_keeps_its_words_for_undo(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-removed", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let passage = Slot::Reading(reading, ReadingText::Passage);
    open_early(&mut page);
    page.click(READING);
    focus(&mut page, passage);
    typed(&mut page, "Still here");

    page.click(READING);
    page.press("delete");
    wait_stored(&mut page, week.early, |stored| {
        stored.sections.item(reading).is_none()
    });
    wait_saved(&mut page);
    page.press("ctrl-z");
    wait_stored(&mut page, week.early, |stored| {
        stored.sections.item(reading).is_some()
    });
    page.click(READING);
    shows(&mut page, passage, "Still here");
    page.close();
}

#[gpui::test]
fn f6_leaves_a_field_with_its_words(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-f6", editing);
    let reading = item(&mut page, week.early, "First reading").id();
    let passage = Slot::Reading(reading, ReadingText::Passage);
    let shell = page.shell.clone();
    let region = move |page: &mut Opened<'_>| {
        let held = page
            .vcx
            .update(|window, cx| shell.read(cx).focused_region(window, cx));
        held.map(|held| held.to_string()).unwrap_or_default()
    };
    open_early(&mut page);
    page.click(READING);
    focus(&mut page, passage);
    typed(&mut page, "Said");

    page.press("f6");
    assert_ne!(region(&mut page), "Main editor");
    wait_stored(&mut page, week.early, |stored| {
        reading_in(stored, reading).text == Some(PrivateText::from("Said"))
    });
    for _ in 0..5 {
        if region(&mut page) != "Main editor" {
            page.press("f6");
        }
    }
    assert_eq!(region(&mut page), "Main editor");
    shows(&mut page, passage, "Said");
    page.close();
}

#[gpui::test]
fn the_pane_scrolls_after_a_click_mark_as_reviewed_and_remove(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-scroll", written);
    let reading = item(&mut page, week.early, "First reading").id();
    open_early(&mut page);
    page.click(READING);

    page.click(KIND);
    scrolls(&mut page, "down");
    scrolls(&mut page, "pagedown");
    page.press("home");

    page.click("button-Mark as reviewed");
    scrolls(&mut page, "pagedown");
    page.press("end");

    // Buttons are found by their label: the last row's is at the end.
    wait_saved(&mut page);
    page.click("button-Remove");
    page.wait_toast("Removed closing exchange 2.");
    scrolls(&mut page, "home");
    let stored = content(&mut page, week.early);
    assert_eq!(reading_in(&stored, reading).exchanges.closing.len(), 1);
    page.close();
}

#[gpui::test]
fn the_focused_field_is_brought_into_view_at_200_per_cent(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-view", written);
    let reading = item(&mut page, week.early, "First reading").id();
    open_early(&mut page);
    // At 200% the item is below what the outline's slideover shows.
    page.click(READING);
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    let shell = page.shell.clone();
    shell.update(page.vcx, |shell, cx| {
        let scale = EnvironmentChange::SetScale(InterfaceScale::Percent200);
        shell.change_from_settings(scale, cx);
    });
    settle(page.vcx);

    page.click(KIND);
    scrolls(&mut page, "end");
    focus(&mut page, Slot::Reading(reading, ReadingText::Title));
    in_view(&mut page, "reading-title");
    focus(&mut page, Slot::Reading(reading, ReadingText::Reference));
    in_view(&mut page, "reading-reference");
    page.close();
}

/// A Library response of one exchange.
fn answer(language: &str, answer: &str) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Other,
        language: language.to_owned(),
        header: HeaderChoice::Inherit,
        exchanges: vec![Exchange {
            id: ExchangeId::from_entity(fresh_entity()),
            prompt: None,
            response: Response {
                speaker: ResponseSpeaker::All,
                text: answer.to_owned(),
            },
        }],
    }
}

/// Stores a Library response, and gives its identity and revision.
fn library_entry(
    parish: &mut Parish<'_>,
    name: &str,
    content: ResponseContent,
) -> (ResponseEntryId, RevisionId) {
    let state = ResponseEntryContent {
        name: name.to_owned(),
        content,
    };
    let made = parish
        .slot
        .with(|storage| storage.create_response_entry(state))
        .expect("open");
    let entry = parish.cx.foreground_executor().block_test(made);
    let entry = entry.expect("entry").entry;
    (entry.id(), entry.revision())
}

fn response_item(title: &str, entry: Option<ResponseEntryId>) -> PlanItem {
    let source = entry.map_or(EntrySource::Unset, EntrySource::Linked);
    let content = ItemContent::Response {
        header: HeaderChoice::Inherit,
        chosen: false,
        source,
    };
    item_of(title, Requirement::Always, content)
}

/// The entries of [`answering`].
struct Shelved {
    week: Week,
    amen: (ResponseEntryId, RevisionId),
    alleluia: ResponseEntryId,
    gloria: ResponseEntryId,
}

/// The 06:00 Mass with two items that follow the entry **Amen**, one with
/// nothing chosen, and a Psalm. The Library also holds an English entry, a
/// second one in the Mass's language and an archived one.
fn answering(parish: &mut Parish<'_>) -> Shelved {
    let week = week(parish);
    let amen = library_entry(parish, "Amen", answer("Cebuano", "Amen."));
    let (alleluia, _) = library_entry(parish, "Alleluia", answer("English", "Alleluia!"));
    let (gloria, _) = library_entry(parish, "Gloria", answer("Cebuano", "Himaya."));
    let (old, _) = library_entry(parish, "Old", answer("Cebuano", "Old."));
    let archived = parish
        .slot
        .with(|storage| storage.archive_response_entry(old))
        .expect("open");
    let archived = parish.cx.foreground_executor().block_test(archived);
    archived.expect("archived");
    let psalm = ItemContent::Psalm {
        header: HeaderChoice::Inherit,
        psalm: PsalmContent::default(),
    };
    let items = vec![
        response_item("Amen", Some(amen.0)),
        response_item("Again", Some(amen.0)),
        response_item("Empty", None),
        item_of("Psalm", Requirement::Required, psalm),
    ];
    let bound = (LinkedEntry::Response(amen.0), amen.1);
    add_to_plan(parish, week.early, items, Some(bound));
    Shelved {
        week,
        amen,
        alleluia,
        gloria,
    }
}

/// [`answering`], after which the Library's **Amen** was changed.
fn outdated(parish: &mut Parish<'_>) -> (Shelved, RevisionId) {
    let shelved = answering(parish);
    let (id, revision) = shelved.amen;
    let session = HistorySessionId::from_entity(fresh_entity());
    let content = answer("Cebuano", "Amen, amen.");
    let saved = parish
        .slot
        .with(|storage| storage.save_response_entry(id, content, session, revision))
        .expect("open");
    let saved = parish.cx.foreground_executor().block_test(saved);
    let newer = saved.expect("saved").entry.revision();
    (shelved, newer)
}

/// What the Library holds of the entry `id`.
fn in_library(page: &mut Opened<'_>, id: ResponseEntryId) -> (RevisionId, ResponseContent) {
    let read = page.slot.with(|storage| storage.response_entry(id));
    let read = page
        .vcx
        .foreground_executor()
        .block_test(read.expect("open"));
    let entry = read.expect("entry").entry;
    (entry.revision(), entry.content().clone())
}

fn source_in(
    stored: &MassPlanContent,
    id: MassItemId,
) -> EntrySource<ResponseEntryId, ResponseContent> {
    match stored.sections.item(id).expect("item").content() {
        ItemContent::Response { source, .. } => source.clone(),
        other => panic!("not a response: {other:?}"),
    }
}

fn psalm_in(stored: &MassPlanContent, id: MassItemId) -> (HeaderChoice, PsalmContent) {
    match stored.sections.item(id).expect("item").content() {
        ItemContent::Psalm { header, psalm } => (header.clone(), psalm.clone()),
        other => panic!("not a Psalm: {other:?}"),
    }
}

/// The only exchange the item holds itself.
fn held(stored: &MassPlanContent, id: MassItemId) -> Exchange {
    let source = source_in(stored, id);
    let content = source.content().expect("its own content");
    content.exchanges[0].clone()
}

/// Lets a dialog finish opening or closing, and a toast go.
fn later(page: &mut Opened<'_>) {
    page.vcx.executor().advance_clock(Duration::from_secs(20));
    settle(page.vcx);
}

/// Opens the 06:00 Mass in a window that shows the whole pane, and selects
/// `row`.
fn select(page: &mut Opened<'_>, row: &str) {
    open_early(page);
    page.vcx.simulate_resize(size(px(1920.0), px(2400.0)));
    settle(page.vcx);
    page.click(row);
}

fn set_window(page: &mut Opened<'_>, (width, height): (f32, f32), scale: InterfaceScale) {
    page.vcx.simulate_resize(size(px(width), px(height)));
    let shell = page.shell.clone();
    shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(scale), cx);
    });
    settle(page.vcx);
}

/// A laptop's window at the largest scale.
fn narrow(page: &mut Opened<'_>) {
    set_window(page, (1366.0, 768.0), InterfaceScale::Percent200);
}

/// The window of [`select`].
fn widen(page: &mut Opened<'_>) {
    set_window(page, (1920.0, 2400.0), InterfaceScale::Percent100);
}

fn go(page: &mut Opened<'_>, destination: Destination) {
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.open(destination, window, cx));
    });
    settle(page.vcx);
}

#[gpui::test]
fn a_move_that_is_refused_leaves_the_keyboard_on_the_button_pressed(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-move-refused", answering);
    let plan = shelved.week.early;
    let id = item(&mut page, plan, "Psalm").id();
    let verses = |stored: &MassPlanContent| {
        let verses = psalm_in(stored, id).1.verses.into_iter();
        verses
            .map(|verse| verse.text.for_operator().to_owned())
            .collect::<Vec<_>>()
    };
    select(&mut page, "outline-item-Psalm");
    page.click("button-Add verse");
    typed(&mut page, "One");
    page.click("button-Add verse");
    typed(&mut page, "Two");
    wait_stored(&mut page, plan, |stored| verses(stored) == ["One", "Two"]);
    wait_saved(&mut page);

    // The button found is the last row's. This move is taken, then not saved.
    page.source.fail_writes.set(true);
    page.click("button-Move up");
    wait_for(&mut page, "plan-save-state-Couldn't save");
    // This one is refused, on a row whose Move down is off.
    page.click("button-Move up");

    page.source.fail_writes.set(false);
    let masses = page.masses();
    let planner = masses.read_with(page.vcx, |masses, _| {
        masses.planner().expect("open").clone()
    });
    planner.update(page.vcx, |planner, cx| planner.retry_save(cx));
    wait_saved(&mut page);
    assert_eq!(verses(&content(&mut page, plan)), ["Two", "One"]);
    page.press("enter");
    wait_stored(&mut page, plan, |stored| verses(stored) == ["One", "Two"]);
    page.close();
}

#[gpui::test]
fn a_psalm_is_written_its_verses_reordered_and_its_header_chosen(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-psalm", answering);
    let plan = shelved.week.early;
    let id = item(&mut page, plan, "Psalm").id();
    let slot = |text| Slot::Psalm(id, text);
    select(&mut page, "outline-item-Psalm");
    assert!(
        page.present("psalm-shows-There is no refrain to show before and after the verses yet.")
    );

    retype(&mut page, slot(PsalmText::Reference), "Ps 23");
    retype(
        &mut page,
        slot(PsalmText::Refrain),
        "The Lord is my shepherd",
    );
    let stored = wait_stored(&mut page, plan, |stored| {
        psalm_in(stored, id).1.refrain.is_some()
    });
    assert_eq!(psalm_in(&stored, id).1.reference.as_deref(), Some("Ps 23"));
    assert!(page.present(
        "psalm-shows-The congregation sees the refrain while the verses are sung; only you see \
         them."
    ));
    assert!(!page.present("psalm-refrain-divided"));

    page.click("button-Add verse");
    typed(&mut page, "He makes me lie down");
    page.click("button-Add verse");
    typed(&mut page, "He leads me");
    let verses = |stored: &MassPlanContent| {
        let verses = psalm_in(stored, id).1.verses.into_iter();
        verses
            .map(|verse| verse.text.for_operator().to_owned())
            .collect::<Vec<_>>()
    };
    wait_stored(&mut page, plan, |stored| {
        verses(stored) == ["He makes me lie down", "He leads me"]
    });
    wait_saved(&mut page);
    // Buttons are found by their label: the last row's is the one found.
    page.click("button-Move up");
    wait_stored(&mut page, plan, |stored| {
        verses(stored) == ["He leads me", "He makes me lie down"]
    });
    wait_saved(&mut page);
    page.click("button-Remove");
    page.wait_toast("Removed verse 2.");
    wait_stored(&mut page, plan, |stored| verses(stored) == ["He leads me"]);
    page.click("button-Undo");
    wait_stored(&mut page, plan, |stored| verses(stored).len() == 2);
    later(&mut page);

    page.click("psalm-project");
    wait_stored(&mut page, plan, |stored| psalm_in(stored, id).1.projected);
    assert!(page.present(
        "psalm-shows-The congregation sees the refrain, then each verse and the refrain again."
    ));

    page.click("item-header");
    page.click("choice-1");
    wait_stored(&mut page, plan, |stored| {
        psalm_in(stored, id).0 == HeaderChoice::Hide
    });
    assert!(page.present("header-shows-No header shows above the refrain."));
    page.click("item-header");
    page.click("choice-2");
    typed(&mut page, "Salmo");
    wait_stored(&mut page, plan, |stored| {
        psalm_in(stored, id).0 == HeaderChoice::Own("Salmo".to_owned())
    });

    focus(&mut page, slot(PsalmText::Refrain));
    page.press("ctrl-a");
    paste(&mut page, "One\n\nTwo");
    // Projected verses take the refrain's place, so none of it stays up.
    assert!(!page.present("psalm-refrain-divided"));
    page.click("psalm-project");
    assert!(page.present("psalm-refrain-divided"));
    page.close();
}

#[gpui::test]
fn customizing_a_response_touches_neither_the_library_nor_another_item(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-customize", answering);
    let plan = shelved.week.early;
    let (entry, _) = shelved.amen;
    let library = in_library(&mut page, entry);
    let again = item(&mut page, plan, "Again");
    let amen = item(&mut page, plan, "Amen");
    let id = amen.id();
    select(&mut page, "outline-item-Amen");
    assert!(page.present("source-From the Library: Amen"));
    wait_for(&mut page, "item-shown-Amen.");
    assert!(
        drawn(
            &mut page,
            Slot::Exchange(id, library.1.exchanges[0].id, Part::Response)
        )
        .is_none()
    );

    page.click("button-Customize for this Mass");
    let stored = wait_stored(&mut page, plan, |stored| {
        matches!(source_in(stored, id), EntrySource::Changed { .. })
    });
    let line = Slot::Exchange(id, held(&stored, id).id, Part::Response);
    wait_saved(&mut page);
    retype(&mut page, line, "Amen for us");
    let stored = wait_stored(&mut page, plan, |stored| {
        held(stored, id).response.text == "Amen for us"
    });
    assert_eq!(in_library(&mut page, entry), library);
    assert_eq!(stored.sections.item(again.id()), Some(&again));

    // The typing is one step of Undo, and the copy another.
    wait_saved(&mut page);
    page.click("outline-item-Again");
    page.press("ctrl-z");
    wait_stored(&mut page, plan, |stored| {
        held(stored, id).response.text == "Amen."
    });
    wait_saved(&mut page);
    page.press("ctrl-z");
    wait_stored(&mut page, plan, |stored| {
        stored.sections.item(id) == Some(&amen)
    });
    page.close();
}

#[gpui::test]
fn returning_to_the_library_asks_when_words_go_and_undo_brings_them_back(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-return", answering);
    let plan = shelved.week.early;
    let (entry, _) = shelved.amen;
    let id = item(&mut page, plan, "Amen").id();
    let linked = |stored: &MassPlanContent| source_in(stored, id) == EntrySource::Linked(entry);
    select(&mut page, "outline-item-Amen");
    wait_for(&mut page, "item-shown-Amen.");

    // A copy with nothing changed goes without a question.
    page.click("button-Customize for this Mass");
    wait_saved(&mut page);
    page.click("button-Return to the Library\u{2019}s version");
    assert_eq!(surface(&mut page), None);
    wait_stored(&mut page, plan, linked);
    later(&mut page);

    page.click("button-Customize for this Mass");
    let stored = wait_stored(&mut page, plan, |stored| !linked(stored));
    let line = Slot::Exchange(id, held(&stored, id).id, Part::Response);
    wait_saved(&mut page);
    retype(&mut page, line, "Mine");
    wait_saved(&mut page);
    page.click("button-Return to the Library\u{2019}s version");
    later(&mut page);
    assert_eq!(
        surface(&mut page).as_deref(),
        Some("Discard this Mass\u{2019}s words?")
    );
    page.click("button-Keep them");
    later(&mut page);
    assert_eq!(held(&content(&mut page, plan), id).response.text, "Mine");

    page.click("button-Return to the Library\u{2019}s version");
    later(&mut page);
    page.click("button-Discard and continue");
    page.wait_toast("Returned to the Library\u{2019}s version.");
    wait_stored(&mut page, plan, linked);
    page.click("button-Undo");
    wait_stored(&mut page, plan, |stored| !linked(stored));
    assert_eq!(held(&content(&mut page, plan), id).response.text, "Mine");
    page.close();
}

#[gpui::test]
fn an_entry_is_chosen_from_those_offered(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-choose", answering);
    let plan = shelved.week.early;
    let id = item(&mut page, plan, "Empty").id();
    select(&mut page, "outline-item-Empty");
    assert!(page.present("source-Nothing chosen yet."));
    assert!(page.present("item-shows-Nothing is chosen, so the congregation has nothing to see."));

    page.click("button-Choose from the Library");
    wait_for(&mut page, "source-pick-row-2");
    // The archived entry is not offered.
    assert!(!page.present("source-pick-row-3"));
    page.press("escape");
    assert!(!page.present("source-picker"));

    // The keyboard is back on the button, and those in the Mass's language
    // come first.
    page.press("enter");
    wait_for(&mut page, "source-pick-row-2");
    page.click("source-pick-row-2");
    let alleluia = shelved.alleluia;
    let stored = wait_stored(&mut page, plan, |stored| {
        source_in(stored, id) == EntrySource::Linked(alleluia)
    });
    assert!(
        stored
            .bindings
            .contains_key(&LinkedEntry::Response(alleluia))
    );
    wait_for(&mut page, "item-shown-Alleluia!");
    page.close();
}

#[gpui::test]
fn a_response_written_for_this_mass_is_dropped_only_when_confirmed(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-own", answering);
    let plan = shelved.week.early;
    let id = item(&mut page, plan, "Empty").id();
    select(&mut page, "outline-item-Empty");

    page.click("button-Write for this Mass only");
    let stored = wait_stored(&mut page, plan, |stored| {
        matches!(source_in(stored, id), EntrySource::Own(_))
    });
    assert!(page.present("source-Written for this Mass only."));
    let line = |part| Slot::Exchange(id, held(&stored, id).id, part);
    assert!(holds_keyboard(&mut page, line(Part::Prompt)));
    wait_saved(&mut page);
    retype(&mut page, line(Part::Prompt), "Ask");
    retype(&mut page, line(Part::Response), "Tubag");
    wait_stored(&mut page, plan, |stored| {
        let exchange = held(stored, id);
        let asked = exchange.prompt.map(|prompt| prompt.text);
        asked == Some(PrivateText::from("Ask")) && exchange.response.text == "Tubag"
    });
    wait_saved(&mut page);

    page.click("button-Change");
    wait_for(&mut page, "source-pick-row-0");
    page.click("source-pick-row-0");
    later(&mut page);
    page.click("button-Keep them");
    later(&mut page);
    assert_eq!(held(&content(&mut page, plan), id).response.text, "Tubag");

    page.click("button-Change");
    page.click("source-pick-row-0");
    later(&mut page);
    page.click("button-Discard and continue");
    let (entry, _) = shelved.amen;
    wait_stored(&mut page, plan, |stored| {
        source_in(stored, id) == EntrySource::Linked(entry)
    });
    page.close();
}

#[gpui::test]
fn a_newer_version_is_offered_and_taken_only_when_asked(cx: &mut TestAppContext) {
    let (mut page, (shelved, newer)) = open(cx, "item-newer", outdated);
    let plan = shelved.week.early;
    let (entry, old) = shelved.amen;
    let followed = LinkedEntry::Response(entry);
    select(&mut page, "outline-item-Amen");
    wait_for(&mut page, "item-shown-Amen.");
    assert!(page.present(
        "source-note-The Library has a newer version. This Mass shows the earlier one until you \
         take it, for every item that follows the entry."
    ));
    assert_eq!(content(&mut page, plan).bindings.get(&followed), Some(&old));

    page.click("button-Use the Library\u{2019}s newer version");
    wait_stored(&mut page, plan, |stored| {
        stored.bindings.get(&followed) == Some(&newer)
    });
    wait_for(&mut page, "item-shown-Amen, amen.");

    wait_saved(&mut page);
    page.press("ctrl-z");
    wait_stored(&mut page, plan, |stored| {
        stored.bindings.get(&followed) == Some(&old)
    });
    page.close();
}

#[gpui::test]
fn a_library_that_cannot_be_read_or_lacks_the_entry_keeps_the_choice(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-missing", answering);
    let plan = shelved.week.early;
    let before = content(&mut page, plan);
    page.source.fail_entries.set(true);
    select(&mut page, "outline-item-Amen");
    wait_for(
        &mut page,
        "source-note-The Library couldn\u{2019}t be read.",
    );

    page.source.fail_entries.set(false);
    page.source.lose_entries.set(true);
    page.click("button-Try again");
    wait_for(
        &mut page,
        "source-note-That entry is no longer in the Library. It stays chosen until you change it.",
    );
    assert!(!page.present("button-Open in Library"));
    assert_eq!(content(&mut page, plan), before);
    page.close();
}

#[gpui::test]
fn open_in_library_and_back_returns_to_the_same_item(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-library", answering);
    let plan = shelved.week.early;
    let (entry, _) = shelved.amen;
    let again = item(&mut page, plan, "Again").id();
    select(&mut page, "outline-item-Again");
    wait_for(&mut page, "button-Open in Library");
    page.click("button-Open in Library");
    wait_for(&mut page, "reusable-detail");
    let shell = page.shell.clone();
    let selected = shell.read_with(page.vcx, |shell, cx| shell.prayers().read(cx).selected());
    assert_eq!(selected, Some(entry));

    go(&mut page, Destination::Masses);
    wait_for(&mut page, "source-From the Library: Amen");
    assert_eq!(opened(&mut page), Some(plan));
    shows(&mut page, Slot::Name(again), "Again");

    // Going anywhere else ends the way back.
    page.click("button-Open in Library");
    go(&mut page, Destination::Themes);
    go(&mut page, Destination::Masses);
    assert_eq!(opened(&mut page), None);
    page.close();
}

#[gpui::test]
fn a_failed_save_keeps_the_answer_typed_and_present_writes_it(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-answer-failed", answering);
    let plan = shelved.week.early;
    let id = item(&mut page, plan, "Empty").id();
    let shell = page.shell.clone();
    select(&mut page, "outline-item-Empty");
    page.click("button-Write for this Mass only");
    let stored = wait_stored(&mut page, plan, |stored| {
        matches!(source_in(stored, id), EntrySource::Own(_))
    });
    let line = Slot::Exchange(id, held(&stored, id).id, Part::Response);
    wait_saved(&mut page);

    page.source.fail_writes.set(true);
    retype(&mut page, line, "Kept");
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    wait_for(&mut page, "plan-save-state-Couldn't save");
    page.click("outline-item-Again");
    page.click("outline-item-Empty");
    shows(&mut page, line, "Kept");

    page.source.fail_writes.set(false);
    page.click("plan-retry");
    wait_saved(&mut page);
    assert_eq!(held(&content(&mut page, plan), id).response.text, "Kept");

    retype(&mut page, line, "Now");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    wait_stored(&mut page, plan, |stored| {
        held(stored, id).response.text == "Now"
    });
    wait_presenting(&mut page);
    page.close();
}

#[gpui::test]
fn quit_writes_a_refrain_just_typed(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-psalm-quit", answering);
    let plan = shelved.week.early;
    let id = item(&mut page, plan, "Psalm").id();
    let shell = page.shell.clone();
    select(&mut page, "outline-item-Psalm");
    focus(&mut page, Slot::Psalm(id, PsalmText::Refrain));
    typed(&mut page, "Last");
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    click(page.vcx, "button-Quit");
    wait_quit(&mut page);
    let refrain = psalm_in(&content(&mut page, plan), id).1.refrain;
    assert_eq!(refrain.as_deref(), Some("Last"));
    page.close();
}

#[gpui::test]
fn an_entry_and_a_psalm_are_filled_by_keyboard_at_200_per_cent(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-answer-keys", answering);
    let plan = shelved.week.early;
    let empty = item(&mut page, plan, "Empty").id();
    let psalm = item(&mut page, plan, "Psalm").id();
    let gloria = shelved.gloria;
    select(&mut page, "outline-item-Empty");
    narrow(&mut page);

    focus(&mut page, Slot::Name(empty));
    page.press("tab");
    page.press("enter");
    wait_for(&mut page, "source-pick-row-0");
    typed(&mut page, "glo");
    in_view(&mut page, "source-picker-search");
    page.press("down");
    in_view(&mut page, "source-pick-row-0");
    page.press("enter");
    wait_stored(&mut page, plan, |stored| {
        source_in(stored, empty) == EntrySource::Linked(gloria)
    });

    // The narrow window's outline may not show the row, so a wide one picks it.
    widen(&mut page);
    page.click("outline-item-Psalm");
    narrow(&mut page);
    focus(&mut page, Slot::Name(psalm));
    page.press("tab");
    typed(&mut page, "Ps 1");
    page.press("tab");
    page.press("tab");
    assert!(holds_keyboard(
        &mut page,
        Slot::Psalm(psalm, PsalmText::Refrain)
    ));
    typed(&mut page, "Happy are they");
    page.press("tab");
    page.press("tab");
    page.press("enter");
    typed(&mut page, "Verse one");
    let stored = wait_stored(&mut page, plan, |stored| {
        let verses = psalm_in(stored, psalm).1.verses;
        verses
            .first()
            .is_some_and(|verse| verse.text == PrivateText::from("Verse one"))
    });
    let (_, held) = psalm_in(&stored, psalm);
    assert_eq!(held.reference.as_deref(), Some("Ps 1"));
    assert_eq!(held.refrain.as_deref(), Some("Happy are they"));
    page.close();
}

#[gpui::test]
fn a_stored_header_of_its_own_can_be_cleared_and_typed_again(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-header-again", answering);
    let plan = shelved.week.early;
    let id = item(&mut page, plan, "Psalm").id();
    let own = |text: &str| HeaderChoice::Own(text.to_owned());
    select(&mut page, "outline-item-Psalm");
    page.click("item-header");
    page.click("choice-2");
    typed(&mut page, "Salmo");
    wait_stored(&mut page, plan, |stored| {
        psalm_in(stored, id).0 == own("Salmo")
    });
    wait_saved(&mut page);

    // Left and come back to, only the stored header keeps the field.
    page.click("outline-item-Empty");
    page.click("outline-item-Psalm");
    focus(&mut page, Slot::Header(id));
    page.press("ctrl-a");
    page.press("backspace");
    wait_stored(&mut page, plan, |stored| {
        psalm_in(stored, id).0 == HeaderChoice::Inherit
    });
    typed(&mut page, "Tubag");
    wait_stored(&mut page, plan, |stored| {
        psalm_in(stored, id).0 == own("Tubag")
    });
    page.close();
}

#[gpui::test]
fn who_says_a_prompt_is_kept_for_its_own_item_only(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-speaker", answering);
    let plan = shelved.week.early;
    let amen = item(&mut page, plan, "Amen").id();
    let again = item(&mut page, plan, "Again").id();
    let changed = |id| {
        move |stored: &MassPlanContent| matches!(source_in(stored, id), EntrySource::Changed { .. })
    };
    select(&mut page, "outline-item-Amen");
    wait_for(&mut page, "item-shown-Amen.");
    page.click("button-Customize for this Mass");
    wait_stored(&mut page, plan, changed(amen));
    wait_saved(&mut page);
    page.click("exchange-prompt-role-1");
    page.click("choice-1");

    page.click("outline-item-Again");
    page.click("button-Customize for this Mass");
    let stored = wait_stored(&mut page, plan, changed(again));
    wait_saved(&mut page);
    let line = Slot::Exchange(again, held(&stored, again).id, Part::Prompt);
    retype(&mut page, line, "Ask");
    let stored = wait_stored(&mut page, plan, |stored| {
        held(stored, again).prompt.is_some()
    });
    let speaker = held(&stored, again).prompt.map(|prompt| prompt.speaker);
    assert_eq!(speaker, Some(PromptSpeaker::default()));
    page.close();
}

#[gpui::test]
fn taking_the_entry_a_copy_came_from_asks_nothing(cx: &mut TestAppContext) {
    let (mut page, (shelved, _)) = open(cx, "item-pick-bound", outdated);
    let plan = shelved.week.early;
    let (entry, _) = shelved.amen;
    let id = item(&mut page, plan, "Again").id();
    select(&mut page, "outline-item-Again");
    wait_for(&mut page, "item-shown-Amen.");
    page.click("button-Customize for this Mass");
    wait_stored(&mut page, plan, |stored| {
        matches!(source_in(stored, id), EntrySource::Changed { .. })
    });
    wait_saved(&mut page);

    // **Amen** still binds the earlier revision, which the copy equals.
    page.click("button-Change");
    wait_for(&mut page, "source-pick-row-0");
    page.click("source-pick-row-0");
    later(&mut page);
    assert_eq!(surface(&mut page), None);
    wait_stored(&mut page, plan, |stored| {
        source_in(stored, id) == EntrySource::Linked(entry)
    });
    page.close();
}

#[gpui::test]
fn a_damaged_entry_stays_chosen_and_offers_no_return(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-damaged", answering);
    let plan = shelved.week.early;
    let id = item(&mut page, plan, "Empty").id();
    select(&mut page, "outline-item-Empty");
    page.click("button-Choose from the Library");
    wait_for(&mut page, "source-pick-row-2");
    page.click("source-pick-row-2");
    wait_for(&mut page, "item-shown-Alleluia!");
    wait_saved(&mut page);
    page.click("button-Customize for this Mass");
    wait_stored(&mut page, plan, |stored| {
        matches!(source_in(stored, id), EntrySource::Changed { .. })
    });
    wait_saved(&mut page);

    // A new visit reads the Library again.
    page.source.damage_entries.set(true);
    go(&mut page, Destination::Themes);
    go(&mut page, Destination::Masses);
    open_early(&mut page);
    page.click("outline-item-Empty");
    wait_for(
        &mut page,
        "source-note-The Library\u{2019}s entry can\u{2019}t be read. It stays chosen until you \
         change it.",
    );
    assert!(!page.present("button-Return to the Library\u{2019}s version"));
    assert!(page.present("button-Change"));
    page.close();
}

#[gpui::test]
fn a_version_that_cannot_be_read_can_be_tried_again(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "item-revision", outdated);
    page.source.fail_revisions.set(true);
    select(&mut page, "outline-item-Amen");
    wait_for(
        &mut page,
        "source-note-The version this Mass uses can\u{2019}t be read.",
    );

    page.source.fail_revisions.set(false);
    page.click("button-Try again");
    wait_for(&mut page, "item-shown-Amen.");
    page.close();
}

/// [`week`], the 06:00 Mass also holding a response of its own that waits on
/// the day, and an optional Psalm with a header of its own.
fn doubtful(parish: &mut Parish<'_>) -> Week {
    let week = week(parish);
    let rule = ConditionalRule::new(RuleMode::IncludeOnlyOn, [LiturgicalDay::Solemnity], []);
    let response = ItemContent::Response {
        header: HeaderChoice::Inherit,
        chosen: false,
        source: EntrySource::Own(answer("Cebuano", "Amen.")),
    };
    let psalm = ItemContent::Psalm {
        header: HeaderChoice::Own("Salmo".to_owned()),
        psalm: PsalmContent::default(),
    };
    let rule = Requirement::Conditional(rule.expect("rule"));
    let items = vec![
        item_of("Maybe", rule, response),
        item_of("Spare", Requirement::Optional, psalm),
    ];
    add_to_plan(parish, week.early, items, None);
    week
}

#[gpui::test]
fn an_item_not_known_to_be_in_the_mass_shows_no_header(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "item-doubtful", doubtful);
    select(&mut page, "outline-item-Maybe");
    assert!(page.present("item-shows-Whether it is in this Mass is not decided yet."));
    assert!(page.present("header-shows-It has no header."));

    page.click("outline-item-Spare");
    page.click("item-Omit");
    wait_stored(&mut page, week.early, |stored| {
        let mut items = stored.sections.sections().iter().flat_map(|at| at.items());
        items.any(|item| item.inclusion().operator() == Some(Override::Omit))
    });
    assert!(page.present(
        "psalm-shows-It is left out of this Mass, so the congregation sees nothing of it."
    ));
    assert!(page.present("header-shows-Its header is \u{201c}Salmo\u{201d}."));
    page.close();
}

#[gpui::test]
fn an_archived_mass_shows_its_answers_and_changes_none(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "item-answer-read-only", |parish| {
        let shelved = answering(parish);
        parish.archive(PlanRecord::Plan(shelved.week.early));
        shelved
    });
    page.tab(2);
    select(&mut page, "outline-item-Amen");
    wait_for(&mut page, "item-shown-Amen.");
    assert!(page.present("source-From the Library: Amen"));
    assert!(page.present("button-Open in Library"));
    for button in [
        "button-Change",
        "button-Customize for this Mass",
        "item-header",
    ] {
        assert!(!page.present(button), "{button}");
    }

    page.click("outline-item-Psalm");
    for control in ["psalm-project", "button-Add verse", "item-header"] {
        assert!(!page.present(control), "{control}");
    }
    page.close();
}

#[gpui::test]
fn an_open_in_library_that_is_refused_leaves_no_way_back(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-way-refused", answering);
    let again = item(&mut page, shelved.week.early, "Again").id();
    select(&mut page, "outline-item-Again");
    wait_for(&mut page, "button-Open in Library");

    page.source.fail_writes.set(true);
    retype(&mut page, Slot::Name(again), "Once more");
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    wait_for(&mut page, "plan-save-state-Couldn't save");
    page.click("button-Open in Library");
    assert_eq!(surface(&mut page).as_deref(), Some(SAVE_GUARD_TITLE));
    page.click("button-Keep editing");
    later(&mut page);
    page.source.fail_writes.set(false);
    page.click("plan-retry");
    wait_saved(&mut page);

    go(&mut page, Destination::Library);
    let shell = page.shell.clone();
    let selected = shell.read_with(page.vcx, |shell, cx| shell.prayers().read(cx).selected());
    assert_eq!(selected, None);
    go(&mut page, Destination::Masses);
    assert_eq!(opened(&mut page), None);
    page.close();
}

#[gpui::test]
fn open_in_library_shows_a_row_that_a_search_hid(cx: &mut TestAppContext) {
    let (mut page, shelved) = open(cx, "item-way-searched", answering);
    let (entry, _) = shelved.amen;
    select(&mut page, "outline-item-Amen");
    wait_for(&mut page, "button-Open in Library");
    page.click("button-Open in Library");
    wait_for(&mut page, "reusable-search");
    page.click("reusable-search");
    typed(&mut page, "zzz");

    go(&mut page, Destination::Masses);
    wait_for(&mut page, "button-Open in Library");
    page.click("button-Open in Library");
    wait_for(&mut page, "reusable-detail");
    let shell = page.shell.clone();
    let listed = shell.read_with(page.vcx, |shell, cx| {
        let browser = shell.prayers().read(cx);
        browser.visible(cx).iter().any(|row| row.id == entry)
    });
    assert!(listed);
    page.close();
}
