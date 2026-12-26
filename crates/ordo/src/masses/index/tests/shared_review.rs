//! The review of a change to a Celebration, before it is saved (T3.10e).

use domain::{
    mass_planning::{
        ConditionalRule, Evaluation, Inclusion, ItemContent, LiturgicalDay, Outcome, Override,
        PlanItem, PlanItemParts, Reason, RuleMode, Season,
    },
    private_text::PrivateText,
};

use gpui::{ScrollDelta, ScrollWheelEvent, point};
use ui::environment::InterfaceScale;

use super::{
    forms::{pick, surface, typed, wait_for},
    planner::{
        add_to_plan, content, lay_out, open_early, opened, revisions, wait_quit, wait_saved,
    },
    theme_chooser::told,
    *,
};
use crate::masses::details::TITLE;

const ASKED: &str = "Save these details?";
const AGAIN: &str = "review-Something was changed since you started. This is your change over what \
    is saved now.";
const NO_DAY: &str = "Kind of day: Not set";
/// Of the list of kinds of day.
const SOLEMNITY: usize = 2;
const UNDO_OFFERED: &str =
    "mass-details-undo-Ctrl+Z takes back the last change to the Celebration.";

/// A Hold that only a Solemnity has, decided by hand or not. A Sunday is none.
fn sprinkling(by_hand: Option<Override>) -> PlanItem {
    let rule = ConditionalRule::new(RuleMode::IncludeOnlyOn, [LiturgicalDay::Solemnity], []);
    let mut inclusion = Inclusion::new(Evaluation {
        outcome: Outcome::Omitted,
        reason: Reason::NotMatched,
    });
    inclusion.set_override(by_hand);
    PlanItem::restore(PlanItemParts {
        id: MassItemId::from_entity(fresh_entity()),
        title: PrivateText::from("Sprinkling"),
        own_title: true,
        requirement: Requirement::Conditional(rule.expect("rule")),
        inclusion,
        theme: None,
        needs_review: false,
        content: ItemContent::Hold,
    })
    .expect("item")
}

/// [`week`], each Mass of All Saints with the Hold: included by hand at 06:00,
/// omitted by hand at 09:00, and left to the rule at 18:00.
fn ruled(parish: &mut Parish<'_>) -> Week {
    let week = week(parish);
    for (plan, by_hand) in [
        (week.early, Some(Override::Include)),
        (week.late, Some(Override::Omit)),
        (week.evening, None),
    ] {
        add_to_plan(parish, plan, vec![sprinkling(by_hand)], None);
    }
    week
}

fn all(page: &mut Opened<'_>, week: &Week) -> [MassPlanContent; 3] {
    [week.early, week.late, week.evening].map(|plan| content(page, plan))
}

/// All Saints as it is stored.
pub(super) fn saints(page: &mut Opened<'_>, week: &Week) -> (RevisionId, CelebrationDetails) {
    let read = page.slot.list();
    let list = page.vcx.foreground_executor().block_test(read);
    let mut found = list.expect("list").celebrations.celebrations.into_iter();
    let found = found.find(|found| found.celebration.id() == week.all_saints);
    let found = found.expect("All Saints").celebration;
    (found.revision(), found.details().clone())
}

/// Changes All Saints as another window would.
fn change_elsewhere(
    page: &mut Opened<'_>,
    week: &Week,
    change: impl FnOnce(&mut CelebrationDetails),
) {
    let (revision, mut details) = saints(page, week);
    change(&mut details);
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = page
        .slot
        .with(|storage| storage.save_celebration(week.all_saints, details, session, revision));
    let saved = page
        .vcx
        .foreground_executor()
        .block_test(saved.expect("open"));
    saved.expect("saved");
}

/// Edits the kind of day from Mass details and saves it.
fn make_solemn(page: &mut Opened<'_>) {
    page.click("button-Mass details");
    page.click("button-Edit the Celebration");
    pick(page, &format!("button-{NO_DAY}"), SOLEMNITY);
    page.click("button-Save");
    assert_eq!(surface(page).as_deref(), Some(ASKED));
    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");
}

#[gpui::test]
fn the_review_names_each_mass_and_the_save_changes_no_mass(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-rules", ruled);
    let before = all(&mut page, &week);
    page.choose(SAINTS, 1);
    pick(&mut page, &format!("button-{NO_DAY}"), SOLEMNITY);
    page.click("button-Save");

    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    assert!(page.present("review-Kind of day: from Not set to Solemnity"));
    assert!(!page.present(AGAIN));
    let rule = "review-Sprinkling: the rule says Omitted, because this Celebration doesn\u{2019}t \
        match it. It would say Included, because this Celebration is Solemnity.";
    for stays in [
        "It stays Included, as chosen by hand.",
        "It stays Omitted, because that was chosen by hand.",
        "It stays Omitted until you change it on the Mass.",
    ] {
        assert!(page.present(&format!("{rule} {stays}")), "{stays}");
    }
    page.wait_checked();
    for readiness in [
        "review-Readiness stays: Incomplete (1).",
        "review-Readiness: Incomplete (1) \u{b7} 1 warning, then Incomplete (1) \u{b7} 2 warnings.",
    ] {
        assert!(page.present(readiness), "{readiness}");
    }
    // Nothing is saved before the one button that saves.
    assert_eq!(saints(&mut page, &week).1.day, None);

    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");
    assert_eq!(surface(&mut page), None);
    let stored = saints(&mut page, &week).1;
    assert_eq!(stored.day, Some(LiturgicalDay::Solemnity));
    assert_eq!(all(&mut page, &week), before);
    page.close();
}

#[gpui::test]
fn keep_editing_saves_nothing_and_keeps_what_is_staged(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-keep", ruled);
    let before = saints(&mut page, &week);
    page.choose(SAINTS, 1);
    pick(&mut page, &format!("button-{NO_DAY}"), SOLEMNITY);
    page.click("button-Save");
    page.click("button-Keep editing");

    assert_eq!(surface(&mut page).as_deref(), Some("Edit details"));
    assert!(page.present("button-Kind of day: Solemnity"));
    assert_eq!(saints(&mut page, &week), before);
    page.close();
}

#[gpui::test]
fn a_change_that_affects_no_mass_is_saved_at_once(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-none", ruled);
    page.choose(SAINTS, 1);
    pick(&mut page, "button-Season: Not set", 1);
    page.click("button-Save");
    page.wait_toast("Saved All Saints. No Mass changes.");
    assert_eq!(surface(&mut page), None);
    assert_eq!(saints(&mut page, &week).1.season, Some(Season::Advent));
    page.close();
}

/// Waits until All Saints is stored with `tags`.
#[track_caller]
fn wait_tags(page: &mut Opened<'_>, week: &Week, tags: &[&str]) {
    let mut seen = Vec::new();
    for _ in 0..200 {
        settle(page.vcx);
        seen = saints(page, week).1.tags;
        if seen == tags {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("expected {tags:?}, stored {seen:?}");
}

#[gpui::test]
fn tags_are_added_removed_and_never_repeated(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-tags", ruled);
    page.choose(SAINTS, 1);
    // Past the title and the three lists.
    page.press("tab tab tab tab tab");
    typed(&mut page, "Patron");
    page.press("enter");
    assert!(page.present("celebration-tag-Patron"));
    assert_eq!(surface(&mut page).as_deref(), Some("Edit details"));

    typed(&mut page, "Patron");
    let repeated = "The Celebration has that tag already.";
    page.press("enter");
    assert_eq!(surface(&mut page).as_deref(), Some("Edit details"));
    assert!(page.present(&format!("celebration-tag-said-{repeated}")));

    // One still in its field is saved too.
    page.press("ctrl-a");
    typed(&mut page, "Fiesta");
    page.click("button-Save");
    page.wait_toast("Saved All Saints. No Mass changes.");
    assert_eq!(saints(&mut page, &week).1.tags, ["Patron", "Fiesta"]);

    page.choose(SAINTS, 1);
    page.click("button-Patron");
    assert!(!page.present("celebration-tag-Patron"));
    page.click("button-Save");
    wait_tags(&mut page, &week, &["Fiesta"]);
    page.close();
}

#[gpui::test]
fn a_mass_changed_during_the_review_is_reviewed_again(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-mass-moved", ruled);
    page.choose(SAINTS, 1);
    pick(&mut page, &format!("button-{NO_DAY}"), SOLEMNITY);
    page.click("button-Save");
    let archived = page.slot.archive(PlanRecord::Plan(week.late));
    let archived = page.vcx.foreground_executor().block_test(archived);
    archived.expect("archived");

    page.click("button-Save changes");
    wait_for(&mut page, AGAIN);
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    assert_eq!(saints(&mut page, &week).1.day, None);
    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");
    let stored = saints(&mut page, &week).1;
    assert_eq!(stored.day, Some(LiturgicalDay::Solemnity));
    page.close();
}

#[gpui::test]
fn a_failed_save_keeps_the_change_and_can_be_tried_again(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-failed", ruled);
    page.choose(SAINTS, 1);
    pick(&mut page, &format!("button-{NO_DAY}"), SOLEMNITY);
    page.click("button-Save");
    page.source.fail_writes.set(true);
    page.click("button-Save changes");
    wait_for(&mut page, "masses-form-error");
    assert_eq!(surface(&mut page).as_deref(), Some("Edit details"));
    assert!(page.present("button-Kind of day: Solemnity"));
    assert_eq!(saints(&mut page, &week).1.day, None);

    page.source.fail_writes.set(false);
    page.click("button-Save");
    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");
    let stored = saints(&mut page, &week).1;
    assert_eq!(stored.day, Some(LiturgicalDay::Solemnity));
    page.close();
}

#[gpui::test]
fn a_mass_that_cannot_be_read_is_said_before_the_save(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-damaged", ruled);
    let broken = PlanRecord::Plan(week.late);
    page.source.damaged.borrow_mut().push(broken);
    page.reload();
    page.choose(SAINTS, 1);
    pick(&mut page, "button-Season: Not set", 1);
    page.click("button-Save");
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    assert!(page.present(
        "review-1 Mass can\u{2019}t be read, so Ordo can\u{2019}t say what changes for it."
    ));
    page.close();
}

#[gpui::test]
fn ctrl_z_in_mass_details_takes_the_shared_change_back(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-undo", ruled);
    let plans = all(&mut page, &week);
    let (first, before) = saints(&mut page, &week);
    let history = revisions(&mut page, week.early);
    open_early(&mut page);
    make_solemn(&mut page);
    assert_eq!(opened(&mut page), Some(week.early));
    let (second, _) = saints(&mut page, &week);

    page.click("button-Mass details");
    assert!(page.present(UNDO_OFFERED));
    page.press("ctrl-z");
    page.wait_toast("Took back the change to All Saints.");
    let (third, after) = saints(&mut page, &week);
    assert_eq!(after, before);
    assert!(third != first && third != second, "a new revision");
    assert_eq!(all(&mut page, &week), plans);
    assert_eq!(revisions(&mut page, week.early), history);

    // Only that one change is taken back.
    assert!(!page.present(UNDO_OFFERED));
    page.press("ctrl-z");
    assert_eq!(saints(&mut page, &week).0, third);
    page.close();
}

#[gpui::test]
fn ctrl_z_never_takes_back_what_someone_else_changed(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-undo-elsewhere", ruled);
    open_early(&mut page);
    make_solemn(&mut page);
    change_elsewhere(&mut page, &week, |details| {
        details.title = "All Hallows".to_owned();
    });
    let theirs = saints(&mut page, &week);

    // Before the page knows of it, the store refuses.
    page.press("ctrl-z");
    page.wait_toast("The change to All Saints wasn\u{2019}t taken back. It has changed since.");
    assert_eq!(saints(&mut page, &week), theirs);

    page.reload();
    page.click("button-Mass details");
    assert!(!page.present(UNDO_OFFERED));
    page.press("ctrl-z");
    assert_eq!(saints(&mut page, &week), theirs);
    page.close();
}

#[gpui::test]
fn a_later_change_to_the_mass_is_undone_first(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-undo-order", ruled);
    open_early(&mut page);
    make_solemn(&mut page);
    let solemn = saints(&mut page, &week);
    let before = content(&mut page, week.early);
    page.click("outline-item-Sprinkling");
    page.click("button-Follow the rule");
    wait_saved(&mut page);
    assert_ne!(content(&mut page, week.early), before);

    page.press("ctrl-z");
    wait_saved(&mut page);
    assert_eq!(content(&mut page, week.early), before);
    assert_eq!(saints(&mut page, &week), solemn);
    page.close();
}

#[gpui::test]
fn the_title_in_the_header_opens_mass_details(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "review-title", ruled);
    open_early(&mut page);
    page.click("masses-plan-title");
    assert_eq!(surface(&mut page).as_deref(), Some(TITLE));
    page.press("escape");
    assert_eq!(surface(&mut page), None);

    // The keyboard is back on the title, and Enter works there.
    page.press("enter");
    assert_eq!(surface(&mut page).as_deref(), Some(TITLE));
    page.close();
}

/// Stages `date` for the Celebration that sentences call `name`, and saves.
fn redate(page: &mut Opened<'_>, name: &str, date: &str) {
    page.choose(name, 1);
    page.press("ctrl-a");
    typed(page, date);
    page.click("button-Save");
    assert_eq!(surface(page).as_deref(), Some(ASKED));
}

#[gpui::test]
fn a_date_in_the_past_says_the_masses_go_to_history(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "review-into-past", ruled);
    redate(&mut page, SAINTS, "2026-10-18");
    assert!(page.present(
        "review-It moves to History as a past Mass. It can\u{2019}t be edited there until you \
         choose Edit past plan."
    ));
    // Nothing is said of the readiness of a past Mass.
    page.wait_checked();
    assert!(!page.present("review-Readiness stays: Incomplete (1)."));
    assert!(!page.present("review-This Mass is past."));
    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");
    assert_eq!(page.group(Tab::History, "All Saints").count, 3);
    page.close();
}

#[gpui::test]
fn a_wrong_past_date_corrected_brings_the_masses_back(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "review-out-of-past", ruled);
    page.tab(1);
    let sunday = "Thirtieth Sunday on Sun 25 Oct 2026";
    redate(&mut page, sunday, "2026-11-15");
    assert!(page.present(
        "review-It moves back to Upcoming, where it can be edited. It is no longer past."
    ));
    assert!(!page.present("review-This Mass is past."));
    page.click("button-Save changes");
    page.wait_toast("Saved Thirtieth Sunday.");
    assert_eq!(page.group(Tab::Upcoming, "Thirtieth Sunday").count, 1);
    page.close();
}

#[gpui::test]
fn a_reworded_title_slide_is_said_to_be_checked_again(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "review-retitled", |parish| {
        let week = week(parish);
        add_to_plan(parish, week.late, vec![told("Yano", None, "Amen")], None);
        week
    });
    page.choose(SAINTS, 1);
    page.press("tab ctrl-a");
    typed(&mut page, "All Hallows");
    page.click("button-Save");
    page.wait_checked();
    assert!(page.present("review-Its title Slide shows the new title."));
    let said = "review-Readiness: Ready, then checked again once this is saved.";
    assert!(page.present(said), "{said}");
    page.close();
}

#[gpui::test]
fn a_change_known_before_the_first_save_is_said_at_once(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-reloaded", ruled);
    page.choose(SAINTS, 1);
    page.press("tab tab tab tab tab");
    typed(&mut page, "Patron");
    page.press("enter");
    pick(&mut page, &format!("button-{NO_DAY}"), SOLEMNITY);
    change_elsewhere(&mut page, &week, |details| {
        details.title = "All Hallows".to_owned();
        details.add_tag("Fiesta").expect("tag");
    });
    page.reload();
    page.click("button-Save");
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    assert!(page.present(AGAIN));
    assert!(page.present("review-Tags: from Fiesta to Fiesta, Patron"));
    page.click("button-Save changes");
    page.wait_toast("Saved All Hallows.");
    let stored = saints(&mut page, &week).1;
    assert_eq!(stored.tags, ["Fiesta", "Patron"]);
    assert_eq!(stored.day, Some(LiturgicalDay::Solemnity));
    page.close();
}

#[gpui::test]
fn ctrl_z_pressed_twice_quickly_takes_back_one_change(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-undo-twice", ruled);
    let before = saints(&mut page, &week).1;
    open_early(&mut page);
    page.click("outline-item-Sprinkling");
    page.click("button-Follow the rule");
    wait_saved(&mut page);
    let plan = content(&mut page, week.early);
    make_solemn(&mut page);

    let gate = page.source.hold_writes();
    page.press("ctrl-z ctrl-z");
    drop(gate);
    page.wait_toast("Took back the change to All Saints.");
    assert_eq!(saints(&mut page, &week).1, before);
    wait_saved(&mut page);
    assert_eq!(
        content(&mut page, week.early),
        plan,
        "the Mass keeps its own"
    );
    page.close();
}

#[gpui::test]
fn ctrl_z_after_the_celebration_was_archived_is_not_offered_again(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-undo-archived", ruled);
    open_early(&mut page);
    make_solemn(&mut page);
    let solemn = saints(&mut page, &week);
    let archived = page.slot.archive(PlanRecord::Celebration(week.all_saints));
    let archived = page.vcx.foreground_executor().block_test(archived);
    archived.expect("archived");

    // The page doesn't know of it yet, so the store refuses.
    page.press("ctrl-z");
    page.wait_toast("The change to All Saints wasn\u{2019}t taken back. Restore it first.");
    assert_eq!(saints(&mut page, &week), solemn);
    let restored = page
        .slot
        .unarchive(PlanRecord::Celebration(week.all_saints));
    let restored = page.vcx.foreground_executor().block_test(restored);
    restored.expect("restored");
    page.reload();
    page.click("button-Mass details");
    assert!(!page.present(UNDO_OFFERED));
    page.close();
}

#[gpui::test]
fn a_failed_undo_is_said_after_the_page_was_left(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-undo-left", ruled);
    open_early(&mut page);
    make_solemn(&mut page);
    let solemn = saints(&mut page, &week);
    page.source.fail_writes.set(true);
    let gate = page.source.hold_writes();
    page.press("ctrl-z");
    page.press("alt-left");
    assert_eq!(opened(&mut page), None);
    drop(gate);
    wait_said(
        &mut page,
        "The change to All Saints wasn\u{2019}t taken back.",
    );
    assert_eq!(saints(&mut page, &week), solemn);
    page.close();
}

/// Waits for a toast that starts with `text`.
#[track_caller]
fn wait_said(page: &mut Opened<'_>, text: &str) {
    for _ in 0..200 {
        settle(page.vcx);
        if page.toasts().iter().any(|toast| toast.starts_with(text)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("no toast {text:?}, only {:?}", page.toasts());
}

/// Asks to quit, and confirms it.
fn quit(page: &mut Opened<'_>) {
    let shell = page.shell.clone();
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    page.click("button-Quit");
}

#[gpui::test]
fn quitting_waits_for_the_change_being_saved(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-quit", ruled);
    page.choose(SAINTS, 1);
    pick(&mut page, &format!("button-{NO_DAY}"), SOLEMNITY);
    page.click("button-Save");
    // Held at the read that comes before the write.
    let gate = page.source.hold();
    page.click("button-Save changes");
    quit(&mut page);
    let shell = page.shell.clone();
    assert!(shell.read_with(page.vcx, |shell, _| !shell.quit_confirmed()));
    drop(gate);
    wait_quit(&mut page);
    let stored = saints(&mut page, &week).1;
    assert_eq!(stored.day, Some(LiturgicalDay::Solemnity));
    page.close();
}

#[gpui::test]
fn quitting_names_a_change_whose_save_is_refused(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "review-quit-refused", ruled);
    page.choose(SAINTS, 1);
    pick(&mut page, &format!("button-{NO_DAY}"), SOLEMNITY);
    page.click("button-Save");
    page.source.fail_writes.set(true);
    let gate = page.source.hold();
    page.click("button-Save changes");
    quit(&mut page);
    drop(gate);
    wait_for(&mut page, "button-Quit without saving");
    let said = page.shell.read_with(page.vcx, |shell, cx| {
        shell.overlays().top_description(cx).expect("said")
    });
    assert!(said.contains("Your changes to All Saints"), "{said}");
    let shell = page.shell.clone();
    assert!(shell.read_with(page.vcx, |shell, _| !shell.quit_confirmed()));
    page.close();
}

#[gpui::test]
fn alt_left_leaves_the_page_from_the_title(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "review-title-alt-left", ruled);
    open_early(&mut page);
    page.click("masses-plan-title");
    page.press("escape");
    // The keyboard is on the title now.
    page.press("alt-left");
    assert_eq!(opened(&mut page), None);
    page.close();
}

#[gpui::test]
fn a_season_and_a_color_are_picked_from_the_supported_ones_or_not_set(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-color", week);
    page.choose(SAINTS, 1);
    for (list, last) in [
        ("button-Season: Not set", 5),
        ("button-Liturgical color: White", 7),
    ] {
        page.click(list);
        assert!(page.present(&format!("choice-{last}")), "{list}");
        assert!(!page.present(&format!("choice-{}", last + 1)), "{list}");
        page.press("escape");
    }
    pick(&mut page, "button-Liturgical color: White", 2);
    page.click("button-Save");
    page.wait_toast("Saved All Saints. No Mass changes.");
    assert_eq!(saints(&mut page, &week).1.color, Some(LiturgicalColor::Red));
    let listed = page.group(Tab::Upcoming, "All Saints").color;
    assert_eq!(listed, Some(LiturgicalColor::Red));
    open_early(&mut page);
    page.click("button-Mass details");
    assert!(page.present("mass-details-Liturgical color-Red"));

    page.click("button-Edit the Celebration");
    pick(&mut page, "button-Liturgical color: Red", 0);
    page.click("button-Save");
    for _ in 0..200 {
        settle(page.vcx);
        if saints(&mut page, &week).1.color.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(saints(&mut page, &week).1.color, None);
    page.close();
}

#[gpui::test]
fn the_review_can_be_read_to_its_end_and_saved_at_200_percent(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-large", ruled);
    page.choose(SAINTS, 1);
    pick(&mut page, &format!("button-{NO_DAY}"), SOLEMNITY);
    page.click("button-Save");
    lay_out(&mut page, 1366.0, 768.0, InterfaceScale::Percent200);
    page.wait_checked();
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));

    let body = page.vcx.debug_bounds("overlay-body-Save these details?");
    let body = body.expect("the body");
    assert!(body.left() >= px(0.0) && body.right() <= px(1366.0));
    for button in ["button-Save changes", "button-Keep editing"] {
        let bounds = page.vcx.debug_bounds(button).expect(button);
        assert!(bounds.top() >= body.bottom(), "{button}");
        assert!(bounds.bottom() <= px(768.0), "{button} is cut off");
        assert!(bounds.right() <= px(1366.0), "{button} is cut off");
    }

    // The last Mass is under the fold, and scrolling brings it up.
    let last = |page: &mut Opened<'_>| {
        let review = page.vcx.debug_bounds("celebration-review");
        review.expect("the review")
    };
    let start = last(&mut page);
    assert!(start.bottom() > body.bottom());
    assert!(start.left() >= body.left() && start.right() <= body.right());
    page.vcx.simulate_event(ScrollWheelEvent {
        position: body.center(),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-5000.0))),
        ..Default::default()
    });
    settle(page.vcx);
    assert!(last(&mut page).bottom() <= body.bottom());

    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");
    let stored = saints(&mut page, &week).1;
    assert_eq!(stored.day, Some(LiturgicalDay::Solemnity));
    page.close();
}

#[gpui::test]
fn a_mass_that_comes_out_of_history_is_checked_like_any_other(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "review-ready-again", week);
    page.tab(1);
    let past = page.group(Tab::History, "Thirtieth Sunday");
    assert_eq!(past.rows[0].standing, None);
    redate(
        &mut page,
        "Thirtieth Sunday on Sun 25 Oct 2026",
        "2026-11-15",
    );
    page.wait_checked();
    // Of a past Mass nothing was known, so only what comes is told. The title
    // Slide has a new date, which is measured once it is saved.
    let words = "Incomplete (1) \u{b7} 2 warnings";
    wait_for(
        &mut page,
        &format!("review-Readiness then: {words}, and checked again once this is saved."),
    );
    page.click("button-Save changes");
    page.wait_toast("Saved Thirtieth Sunday.");
    page.wait_checked();
    let back = page.group(Tab::Upcoming, "Thirtieth Sunday");
    let standing = back.rows[0].standing.expect("checked");
    assert_eq!(standing.words(), words);
    page.close();
}

#[gpui::test]
fn a_review_left_open_past_midnight_is_made_again_before_the_save(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "review-midnight", ruled);
    page.clock.set(moment(11, 1, 23, 59));
    // A new source and clock start the wait from that time.
    let (source, clock) = (page.source.clone(), page.clock.clone());
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.set_masses(source, clock, window, cx));
    });
    page.wait_ready();
    let before = all(&mut page, &week);
    page.choose(SAINTS, 1);
    pick(&mut page, &format!("button-{NO_DAY}"), SOLEMNITY);
    page.click("button-Save");
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    assert!(!page.present("review-This Mass is past."));

    page.clock.set(moment(11, 2, 0, 0));
    page.vcx.executor().advance_clock(Duration::from_secs(62));
    settle(page.vcx);
    page.click("button-Save changes");
    wait_for(&mut page, AGAIN);
    assert!(page.present("review-This Mass is past."));
    assert_eq!(saints(&mut page, &week).1.day, None);

    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");
    let stored = saints(&mut page, &week).1;
    assert_eq!(stored.day, Some(LiturgicalDay::Solemnity));
    assert_eq!(all(&mut page, &week), before);
    page.close();
}
