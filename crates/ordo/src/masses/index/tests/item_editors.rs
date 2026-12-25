//! The middle pane's editor of the selected item (T3.9c): what each change
//! stores, what the pane says, and that words typed are never lost.

use domain::{
    identity::{MassItemId, MassPlanId},
    mass_planning::{
        ConditionalRule, Evaluation, Inclusion, ItemContent, LiturgicalDay, Outcome, Override,
        PlanItem, PlanItemParts, ReadingContent, ReadingRole, Reason, Requirement, RuleMode,
    },
    private_text::PrivateText,
    reusable_content::PromptSpeaker,
};
use gpui::{ClipboardItem, TestAppContext, px, size};
use storage::MassPlanContent;
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{
    forms::{typed, wait_for},
    planner::{add_to_plan, content, linked, open_early, opened, revisions, wait_saved},
    *,
};
use crate::{
    library::binding::Input,
    masses::item_editors::{ReadingText, Slot},
};

const AMEN: &str = "outline-item-Amen";
const SONG: &str = "outline-item-Entrance Song";
const READING: &str = "outline-item-First reading";
const HOLD: &str = "outline-item-Sprinkling";
const BLACKOUT: &str = "outline-item-Pause";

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

/// [`linked`], the 06:00 Mass also holding a Reading, a Hold that depends on
/// the day and a Blackout.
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
    assert!(page.present(
        "item-shows-The congregation sees a black screen. The next Cue then goes live as usual."
    ));
    assert!(page.present(rule));
    assert!(!page.present("button-Follow the rule"));

    page.click("item-Include");
    wait_stored(&mut page, week.early, |stored| {
        chosen(stored) == Some(Override::Include)
    });
    assert!(page.present(rule), "the rule's own answer is still said");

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
    assert!(
        page.present(
            "reading-shows-The congregation sees only the title while the passage is read."
        )
    );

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
        add_to_plan(parish, plan, vec![first_reading()], None);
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
