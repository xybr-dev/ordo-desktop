//! The middle pane's editor of the selected item (T3.9c): what each change
//! stores, what the pane says, and that words typed are never lost.

use domain::{
    identity::{ExchangeId, MassItemId, MassPlanId},
    mass_planning::{
        ConditionalRule, Evaluation, Inclusion, ItemContent, LiturgicalDay, Outcome, Override,
        PlanItem, PlanItemParts, ReadingContent, ReadingExchanges, ReadingRole, Reason,
        Requirement, RuleMode,
    },
    private_text::PrivateText,
    reusable_content::{Exchange, Prompt, PromptSpeaker, Response, ResponseSpeaker},
};
use gpui::{ClipboardItem, TestAppContext, px, size};
use storage::MassPlanContent;
use ui::environment::{EnvironmentChange, InterfaceScale};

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
        item_editors::{ReadingText, Slot},
    },
    shell::SAVE_GUARD_TITLE,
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
        Slot::Reading(reading, ReadingText::Response(first)),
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
        Slot::Reading(reading, ReadingText::Prompt(second)),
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
    focus(
        &mut page,
        Slot::Reading(reading, ReadingText::Prompt(first)),
    );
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
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    let shell = page.shell.clone();
    shell.update(page.vcx, |shell, cx| {
        let scale = EnvironmentChange::SetScale(InterfaceScale::Percent200);
        shell.change_from_settings(scale, cx);
    });
    settle(page.vcx);
    page.click("plan-open-Outline");
    page.click(READING);

    // Picking the item leaves the keyboard on the pane, which scrolls.
    scrolls(&mut page, "end");
    focus(&mut page, Slot::Reading(reading, ReadingText::Title));
    in_view(&mut page, "reading-title");
    focus(&mut page, Slot::Reading(reading, ReadingText::Reference));
    in_view(&mut page, "reading-reference");
    page.close();
}
