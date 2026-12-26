//! Mass details over the planner (T3.10c).

use domain::{
    mass_planning::{ItemContent, PsalmContent, ReadingContent, Season},
    private_text::PrivateText,
    projected_header::HeaderChoice,
};
use ui::environment::InterfaceScale;

use super::{
    forms::{pick, surface, typed, wait_for},
    inspector::{NEXT, wait_seen},
    planner::{add_to_plan, content, lay_out, open_early, opened, revisions, wait_saved},
    theme_chooser::{restored, told},
    *,
};
use crate::{
    masses::details::{LEAVE_TITLE, MassDetails, NameSlot, TITLE, TextSlot},
    shell::rail::Destination,
};

const BUTTON: &str = "button-Mass details";
const SAVE_FAILED: &str = "plan-save-state-Couldn't save";

fn details(page: &mut Opened<'_>) -> Entity<MassDetails> {
    let masses = page.masses();
    let held = masses.read_with(page.vcx, |masses, cx| {
        let planner = masses.planner().expect("planner");
        planner.read(cx).details_slideover.clone()
    });
    held.expect("Mass details are up")
}

fn text(page: &mut Opened<'_>, slot: TextSlot) -> String {
    details(page).read_with(page.vcx, |details, cx| details.text(slot, cx))
}

fn name(page: &mut Opened<'_>, slot: NameSlot) -> String {
    details(page).read_with(page.vcx, |details, cx| details.name(slot, cx))
}

fn retype(page: &mut Opened<'_>, slot: TextSlot, text: &str) {
    let details = details(page);
    page.vcx.update(|window, cx| {
        details.update(cx, |details, cx| details.focus_text(slot, window, cx))
    });
    settle(page.vcx);
    page.press("ctrl-a");
    typed(page, text);
}

fn rename(page: &mut Opened<'_>, slot: NameSlot, text: &str) {
    let details = details(page);
    page.vcx.update(|window, cx| {
        details.update(cx, |details, cx| details.focus_name(slot, window, cx))
    });
    settle(page.vcx);
    page.press("ctrl-a");
    typed(page, text);
}

fn open_details(page: &mut Opened<'_>) {
    page.click(BUTTON);
    assert_eq!(surface(page).as_deref(), Some(TITLE));
}

fn reading(title: &str, written: bool) -> domain::mass_planning::PlanItem {
    let reading = ReadingContent {
        reference: written.then(|| "Is 1:1".to_owned()),
        text: written.then(|| PrivateText::from("Pulong")),
        ..ReadingContent::default()
    };
    let content = ItemContent::Reading {
        role: None,
        own_exchanges: false,
        reading,
    };
    restored(title, None, content)
}

fn psalm() -> domain::mass_planning::PlanItem {
    let content = ItemContent::Psalm {
        header: HeaderChoice::Inherit,
        psalm: PsalmContent {
            refrain: Some("Ginoo".to_owned()),
            ..PsalmContent::default()
        },
    };
    restored("Salmo", None, content)
}

/// [`week`], the 06:00 Mass with a General Presentation, two written Readings, an
/// empty one and a written Psalm.
fn read(parish: &mut Parish<'_>) -> Week {
    let week = week(parish);
    let items = vec![
        told("Yano", None, "Amen"),
        reading("Una", true),
        psalm(),
        reading("Ikaduha", true),
        reading("Wala", false),
    ];
    add_to_plan(parish, week.early, items, None);
    week
}

/// The names of the items with a review mark.
fn marked(content: &MassPlanContent) -> Vec<String> {
    let items = content.sections.sections().iter().flat_map(|at| at.items());
    items
        .filter(|item| item.needs_review())
        .map(|item| item.title().for_operator().to_owned())
        .collect()
}

#[gpui::test]
fn mass_details_open_inside_the_window_and_leave_the_planner_as_it_was(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "details-open", read);
    open_early(&mut page);
    for scale in [InterfaceScale::Percent100, InterfaceScale::Percent200] {
        lay_out(&mut page, 1366.0, 768.0, scale);
        let wide = scale == InterfaceScale::Percent100;
        if wide {
            page.click("outline-item-Una");
            wait_seen(&mut page, |seen| seen.0 == 1);
            page.click(NEXT);
            wait_seen(&mut page, |seen| seen.0 == 2);
        }
        let middle = page.vcx.debug_bounds("plan-middle");
        open_details(&mut page);
        assert!(page.present("mass-details-shared"));
        assert!(page.present("mass-details-own"));
        let body = page
            .vcx
            .debug_bounds("overlay-body-Mass details")
            .expect("the body");
        assert!(body.left() >= px(0.0) && body.right() <= px(1366.0));
        assert!(body.top() >= px(0.0) && body.bottom() <= px(768.0));

        // The last control is scrolled to by the keyboard alone.
        retype(&mut page, TextSlot::Notes, "Ihanda");
        let notes = page
            .vcx
            .debug_bounds("mass-details-notes")
            .expect("the notes");
        assert!(notes.top() < body.bottom() && notes.bottom() <= body.bottom() + px(1.0));
        page.press("ctrl-a");
        page.press("backspace");
        wait_saved(&mut page);

        page.press("escape");
        assert_eq!(surface(&mut page), None);
        assert_eq!(page.vcx.debug_bounds("plan-middle"), middle);
        if wide {
            assert!(page.present("plan-about-item"));
            wait_seen(&mut page, |seen| seen.0 == 2);
        }
    }
    page.close();
}

#[gpui::test]
fn shared_and_own_fields_are_told_apart_and_nothing_names_a_rank(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "details-groups", read);
    open_early(&mut page);
    open_details(&mut page);
    for shown in [
        "mass-details-Title-All Saints",
        "mass-details-Celebration date-Sun 1 Nov 2026",
        "mass-details-Season-Not set",
        "mass-details-Liturgical color-White",
        "mass-details-Kind of day-Not set",
        "mass-details-Tags-None",
        "mass-details-date",
        "mass-details-time",
        "mass-details-language",
        "mass-details-choir",
        "mass-details-presider",
        "mass-details-location",
        "mass-details-notes",
    ] {
        assert!(page.present(shown), "{shown}");
    }
    for absent in ["mass-details-Rank", "mass-details-Grade"] {
        assert!(!page.present(absent), "{absent}");
    }
    page.close();
}

#[gpui::test]
fn each_choice_is_one_revision_and_one_step_of_undo(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-choices", read);
    let first = revisions(&mut page, week.early);
    let late = content(&mut page, week.late);
    open_early(&mut page);
    open_details(&mut page);
    assert!(page.present("button-Choir: Not assigned"));

    pick(&mut page, "button-Choir: Not assigned", 1);
    wait_saved(&mut page);
    assert!(content(&mut page, week.early).details.choir.is_some());
    page.click("radio-mass-details-day-1");
    wait_saved(&mut page);
    let evening = content(&mut page, week.early).schedule;
    assert!(evening.anticipated);
    assert_eq!(evening.date, CivilDate::parse("2026-10-31").expect("date"));
    assert_eq!(revisions(&mut page, week.early), first + 2);

    page.press("ctrl-z");
    wait_saved(&mut page);
    assert!(!content(&mut page, week.early).schedule.anticipated);
    page.press("ctrl-z");
    wait_saved(&mut page);
    assert_eq!(content(&mut page, week.early).details.choir, None);
    assert!(page.present("button-Choir: Not assigned"));
    assert_eq!(content(&mut page, week.late), late);
    page.close();
}

#[gpui::test]
fn known_names_are_offered_and_any_other_text_is_taken(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-names", read);
    let first = revisions(&mut page, week.early);
    open_early(&mut page);
    open_details(&mut page);

    rename(&mut page, NameSlot::Location, "Chapel");
    page.press("enter");
    wait_saved(&mut page);
    let stored = content(&mut page, week.early).details.location;
    assert_eq!(stored.as_deref(), Some("Chapel of San Isidro"));

    let before = revisions(&mut page, week.early);
    rename(&mut page, NameSlot::Presider, "Bishop Visitor");
    page.press("tab");
    wait_saved(&mut page);
    let stored = content(&mut page, week.early).details.presider;
    assert_eq!(stored.as_deref(), Some("Bishop Visitor"));
    assert_eq!(revisions(&mut page, week.early), before + 1);
    assert!(before > first);

    page.press("ctrl-z");
    wait_saved(&mut page);
    assert_eq!(content(&mut page, week.early).details.presider, None);
    assert_eq!(name(&mut page, NameSlot::Presider), "");
    assert_eq!(name(&mut page, NameSlot::Location), "Chapel of San Isidro");
    page.close();
}

#[gpui::test]
fn time_and_notes_save_as_they_are_typed(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-typed", read);
    let first = revisions(&mut page, week.early);
    open_early(&mut page);
    open_details(&mut page);
    retype(&mut page, TextSlot::Time, "7:30 AM");
    wait_saved(&mut page);
    let time = content(&mut page, week.early).schedule.time;
    assert_eq!(time, CivilTime::parse("07:30").expect("time"));
    retype(&mut page, TextSlot::Notes, "Una");
    page.press("enter");
    typed(&mut page, "Ikaduha");
    wait_saved(&mut page);
    let notes = content(&mut page, week.early).details.notes;
    assert_eq!(notes.as_deref(), Some("Una\nIkaduha"));
    assert_eq!(revisions(&mut page, week.early), first + 2);
    page.close();
}

#[gpui::test]
fn a_change_of_language_says_first_what_it_marks_and_is_one_step(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-language", read);
    let before = content(&mut page, week.early);
    let first = revisions(&mut page, week.early);
    open_early(&mut page);
    open_details(&mut page);
    let english = domain::song_library::languages()
        .iter()
        .position(|each| each.name() == "English")
        .expect("listed");

    pick(&mut page, "button-Language: Cebuano", english);
    let asked = "Change the language to English?";
    assert_eq!(surface(&mut page).as_deref(), Some(asked));
    let said = page.shell.read_with(page.vcx, |shell, cx| {
        shell.overlays().top_description(cx).expect("said")
    });
    assert_eq!(
        said.as_ref(),
        "2 Readings and 1 Psalm will be marked for review. Nothing is translated: all words and \
         Songs stay as they are."
    );
    page.click("button-Keep the language");
    assert_eq!(content(&mut page, week.early), before);
    assert!(page.present("button-Language: Cebuano"));

    pick(&mut page, "button-Language: Cebuano", english);
    page.click("button-Change language");
    wait_saved(&mut page);
    let after = content(&mut page, week.early);
    assert_eq!(after.language, "English");
    assert_eq!(marked(&after), ["Una", "Salmo", "Ikaduha"]);
    assert_eq!(revisions(&mut page, week.early), first + 1);
    assert_eq!(surface(&mut page).as_deref(), Some(TITLE));

    page.press("ctrl-z");
    wait_saved(&mut page);
    assert_eq!(content(&mut page, week.early), before);
    page.close();
}

#[gpui::test]
fn a_save_that_fails_keeps_what_was_typed_and_asks_before_closing(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-failed", read);
    open_early(&mut page);
    open_details(&mut page);
    page.source.fail_writes.set(true);
    retype(&mut page, TextSlot::Notes, "Ihanda");
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    wait_for(&mut page, "mass-details-failed");
    assert!(page.present(SAVE_FAILED));

    // Said where it stays in view while the fields scroll.
    let said = page.shell.read_with(page.vcx, |shell, cx| {
        shell.overlays().top_description(cx).expect("said")
    });
    assert!(said.contains("save the latest changes"), "{said}");
    page.press("escape");
    assert_eq!(surface(&mut page).as_deref(), Some(LEAVE_TITLE));
    page.click("button-Keep editing");
    assert_eq!(text(&mut page, TextSlot::Notes), "Ihanda");

    page.source.fail_writes.set(false);
    // The keyboard goes up past the date and the Celebration to the retry.
    let details = details(&mut page);
    page.vcx.update(|window, cx| {
        details.update(cx, |details, cx| {
            details.focus_text(TextSlot::Time, window, cx)
        });
    });
    page.press("shift-tab shift-tab shift-tab");
    page.click("mass-details-retry");
    wait_saved(&mut page);
    let notes = content(&mut page, week.early).details.notes;
    assert_eq!(notes.as_deref(), Some("Ihanda"));
    page.close();
}

#[gpui::test]
fn a_time_that_cannot_be_read_changes_nothing_and_is_asked_about(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-time", read);
    let before = content(&mut page, week.early);
    open_early(&mut page);
    open_details(&mut page);
    retype(&mut page, TextSlot::Time, "sayo");
    wait_saved(&mut page);
    assert_eq!(content(&mut page, week.early), before);

    page.press("escape");
    assert_eq!(surface(&mut page).as_deref(), Some(LEAVE_TITLE));
    page.click("button-Keep editing");
    assert_eq!(text(&mut page, TextSlot::Time), "sayo");

    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.open(Destination::Library, window, cx));
    });
    settle(page.vcx);
    assert_eq!(surface(&mut page).as_deref(), Some(LEAVE_TITLE));
    assert_eq!(opened(&mut page), Some(week.early));
    page.click("button-Close anyway");
    settle(page.vcx);
    assert_eq!(surface(&mut page), None);
    assert_eq!(opened(&mut page), None);
    assert_eq!(content(&mut page, week.early), before);
    page.close();
}

#[gpui::test]
fn a_past_mass_shows_the_same_fields_and_says_why_they_are_not_edited(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "details-past", read);
    page.tab(1);
    page.click("mass-row-Thirtieth Sunday-07:00");
    page.press("enter");
    open_details(&mut page);
    for shown in [
        "mass-details-read-only",
        "mass-details-Title-Thirtieth Sunday",
        "mass-details-Time-07:00 (7:00 AM)",
        "mass-details-Choir-Not assigned",
        "mass-details-Private notes-None",
    ] {
        assert!(page.present(shown), "{shown}");
    }
    assert!(!page.present("mass-details-notes"));
    assert!(!page.present("mass-details-edit-celebration"));
    page.press("escape");

    page.click("button-Edit past plan");
    open_details(&mut page);
    assert!(!page.present("mass-details-read-only"));
    assert!(page.present("mass-details-notes"));
    page.close();
}

#[gpui::test]
fn a_mass_archived_meanwhile_can_only_be_read(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-archived", read);
    open_early(&mut page);
    open_details(&mut page);
    let archived = page.slot.archive(PlanRecord::Plan(week.early));
    let archived = page.vcx.foreground_executor().block_test(archived);
    archived.expect("archived");
    page.reload();
    assert!(page.present("mass-details-read-only"));
    assert!(!page.present("mass-details-notes"));
    page.close();
}

#[gpui::test]
fn the_celebration_is_edited_from_here_and_the_page_stays(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-celebration", read);
    let plans = [week.early, week.late, week.evening];
    let before = plans.map(|plan| content(&mut page, plan));
    open_early(&mut page);
    page.click("outline-item-Yano");
    open_details(&mut page);
    page.click("button-Edit the Celebration");
    assert_eq!(surface(&mut page).as_deref(), Some("Edit details"));
    pick(&mut page, "button-Season: Not set", 1);
    page.click("button-Save");
    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");

    assert_eq!(opened(&mut page), Some(week.early));
    assert!(page.present("plan-about-item"));
    let season = page.masses().read_with(page.vcx, |masses, cx| {
        let records = masses.store.read(cx).records();
        let found = records.plans.celebration(week.all_saints);
        found.expect("read").details().season
    });
    assert_eq!(season, Some(Season::Advent));
    assert_eq!(plans.map(|plan| content(&mut page, plan)), before);
    open_details(&mut page);
    assert!(page.present("mass-details-Season-Advent"));
    page.close();
}
