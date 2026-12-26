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
    planner::{
        add_to_plan, content, lay_out, open_early, opened, revisions, save_elsewhere, wait_quit,
        wait_saved,
    },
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

pub(super) fn name(page: &mut Opened<'_>, slot: NameSlot) -> String {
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

pub(super) fn rename(page: &mut Opened<'_>, slot: NameSlot, text: &str) {
    let details = details(page);
    page.vcx.update(|window, cx| {
        details.update(cx, |details, cx| details.focus_name(slot, window, cx))
    });
    settle(page.vcx);
    page.press("ctrl-a");
    typed(page, text);
}

pub(super) fn open_details(page: &mut Opened<'_>) {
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
    // Decision 82 names the fields; how high a day ranks is a value of one.
    let details = details(&mut page);
    let labels = details.read_with(page.vcx, |details, cx| details.labels(cx));
    assert!(labels.iter().any(|label| label == "Kind of day"));
    assert!(labels.iter().any(|label| label == "mass-details-presider"));
    for label in labels {
        let words = label.to_lowercase();
        for rank in ["grade", "rank", "solemnity", "feast", "memorial"] {
            assert!(!words.contains(rank), "{label}");
        }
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
    page.wait_toast("Saved All Saints. No Mass changes.");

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

fn description(page: &mut Opened<'_>) -> String {
    let said = page
        .shell
        .read_with(page.vcx, |shell, cx| shell.overlays().top_description(cx));
    said.expect("said").to_string()
}

/// Waits for a save without letting the pause in typing pass.
#[track_caller]
fn wait_stored(page: &mut Opened<'_>, plan: MassPlanId, is: impl Fn(&MassPlanContent) -> bool) {
    for _ in 0..200 {
        settle(page.vcx);
        if is(&content(page, plan)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("never stored");
}

fn language(name: &str) -> usize {
    let mut listed = domain::song_library::languages().iter();
    listed.position(|each| each.name() == name).expect("listed")
}

/// Moves All Saints a week on, as in another window.
fn move_celebration(page: &mut Opened<'_>, week: &Week) {
    let (mut details, revision) = page.masses().read_with(page.vcx, |masses, cx| {
        let records = masses.store.read(cx).records();
        let found = records.plans.celebration(week.all_saints).expect("read");
        (found.details().clone(), found.revision())
    });
    details.date = CivilDate::parse("2026-11-08").expect("date");
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = page
        .slot
        .with(|storage| storage.save_celebration(week.all_saints, details, session, revision));
    let saved = page
        .vcx
        .foreground_executor()
        .block_test(saved.expect("open"));
    saved.expect("saved");
    page.reload();
}

#[gpui::test]
fn a_time_typed_before_the_date_fits_is_saved_with_the_date(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-moved", read);
    open_early(&mut page);
    open_details(&mut page);
    move_celebration(&mut page, &week);
    assert!(page.present("mass-details-mismatch"));
    let before = content(&mut page, week.early);

    retype(&mut page, TextSlot::Time, "7:30 PM");
    wait_saved(&mut page);
    assert!(page.present("mass-details-time-Not saved yet. Choose a date above first."));
    assert_eq!(content(&mut page, week.early), before);
    page.press("escape");
    assert_eq!(surface(&mut page).as_deref(), Some(LEAVE_TITLE));
    assert_eq!(
        description(&mut page),
        "The Mass stays at 06:00 (6:00 AM). The time you typed is saved only once you choose a \
         date that fits the Celebration."
    );
    page.click("button-Keep editing");

    page.click("radio-mass-details-day-0");
    wait_saved(&mut page);
    let schedule = content(&mut page, week.early).schedule;
    assert_eq!(schedule.date, CivilDate::parse("2026-11-08").expect("date"));
    assert_eq!(schedule.time, CivilTime::parse("19:30").expect("time"));
    assert_eq!(text(&mut page, TextSlot::Time), "19:30");
    assert!(page.present("mass-details-time-Stored as 19:30 (7:30 PM)."));
    page.press("escape");
    assert_eq!(surface(&mut page), None);
    page.close();
}

#[gpui::test]
fn two_names_typed_at_once_are_two_steps_of_undo(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-two-names", read);
    let first = revisions(&mut page, week.early);
    open_early(&mut page);
    open_details(&mut page);
    rename(&mut page, NameSlot::Presider, "Bishop Visitor");
    rename(&mut page, NameSlot::Location, "Plaza");
    page.press("tab");
    wait_saved(&mut page);
    assert_eq!(revisions(&mut page, week.early), first + 2);

    page.press("ctrl-z");
    wait_saved(&mut page);
    let left = content(&mut page, week.early).details;
    assert_eq!(left.presider.as_deref(), Some("Bishop Visitor"));
    assert_eq!(left.location, None);
    assert_eq!(revisions(&mut page, week.early), first + 3);
    page.close();
}

#[gpui::test]
fn a_name_picked_from_the_list_is_a_step_of_its_own(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-picked", read);
    let first = revisions(&mut page, week.early);
    open_early(&mut page);
    open_details(&mut page);
    rename(&mut page, NameSlot::Location, "Chapel");
    page.press("enter tab");
    wait_saved(&mut page);
    let stored = content(&mut page, week.early).details.location;
    assert_eq!(stored.as_deref(), Some("Chapel of San Isidro"));
    assert_eq!(revisions(&mut page, week.early), first + 2);

    page.press("ctrl-z");
    wait_saved(&mut page);
    let stored = content(&mut page, week.early).details.location;
    assert_eq!(stored.as_deref(), Some("Chapel"));
    assert_eq!(name(&mut page, NameSlot::Location), "Chapel");
    page.close();
}

#[gpui::test]
fn undo_is_offered_for_the_language_until_something_else_changes(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "details-language-since", read);
    open_early(&mut page);
    open_details(&mut page);
    pick(&mut page, "button-Language: Cebuano", language("English"));
    page.click("button-Change language");
    wait_saved(&mut page);
    let marked = "mass-details-marked-Marked for review: 2 Readings and 1 Psalm.";
    let offered = format!("{marked} Ctrl+Z takes the change of language back.");
    assert!(page.present(&offered));

    retype(&mut page, TextSlot::Notes, "Ihanda");
    assert!(!page.present(&offered));
    assert!(page.present(marked));
    page.close();
}

#[gpui::test]
fn a_reading_marked_before_is_told_apart_from_those_a_language_marks(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-marked-before", |parish| {
        let week = week(parish);
        let mut before = reading("Una", true).parts().clone();
        before.needs_review = true;
        let before = domain::mass_planning::PlanItem::restore(before).expect("item");
        let items = vec![before, reading("Ikaduha", true), psalm()];
        add_to_plan(parish, week.early, items, None);
        week
    });
    open_early(&mut page);
    open_details(&mut page);
    pick(&mut page, "button-Language: Cebuano", language("English"));
    assert_eq!(
        description(&mut page),
        "1 Reading and 1 Psalm will be marked for review. 1 is marked already and stays so. \
         Nothing is translated: all words and Songs stay as they are."
    );
    page.click("button-Change language");
    wait_saved(&mut page);
    let after = content(&mut page, week.early);
    assert_eq!(marked(&after), ["Una", "Ikaduha", "Salmo"]);
    page.close();
}

#[gpui::test]
fn a_language_that_can_no_longer_be_changed_says_why(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-language-late", read);
    open_early(&mut page);
    open_details(&mut page);
    pick(&mut page, "button-Language: Cebuano", language("English"));
    let archived = page.slot.archive(PlanRecord::Plan(week.early));
    let archived = page.vcx.foreground_executor().block_test(archived);
    archived.expect("archived");
    page.reload();
    page.click("button-Change language");
    page.wait_toast("The language wasn\u{2019}t changed: this Mass can no longer be changed here.");
    assert_eq!(content(&mut page, week.early).language, "Cebuano");
    page.close();
}

#[gpui::test]
fn a_mass_of_an_archived_celebration_says_so(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-held", read);
    open_early(&mut page);
    open_details(&mut page);
    let archived = page.slot.archive(PlanRecord::Celebration(week.all_saints));
    let archived = page.vcx.foreground_executor().block_test(archived);
    archived.expect("archived");
    page.reload();
    assert!(page.present(
        "mass-details-why-This Mass is archived with its Celebration, so its details can\u{2019}t \
         be changed."
    ));
    page.close();
}

#[gpui::test]
fn mass_details_stay_up_when_the_celebration_cannot_be_edited(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "details-unread", read);
    open_early(&mut page);
    open_details(&mut page);
    page.source.fail_reads.set(true);
    page.reload();
    page.click("button-Edit the Celebration");
    page.wait_toast("The Celebrations and Mass plans couldn\u{2019}t be read.");
    assert_eq!(surface(&mut page).as_deref(), Some(TITLE));
    page.close();
}

#[gpui::test]
fn what_was_just_typed_is_saved_on_the_way_out(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-pending", read);
    open_early(&mut page);
    open_details(&mut page);
    retype(&mut page, TextSlot::Notes, "Ihanda");
    page.click("button-Edit the Celebration");
    assert_eq!(surface(&mut page).as_deref(), Some("Edit details"));
    wait_stored(&mut page, week.early, |stored| {
        stored.details.notes.as_deref() == Some("Ihanda")
    });
    page.press("escape");
    assert_eq!(surface(&mut page), None);

    open_details(&mut page);
    retype(&mut page, TextSlot::Notes, "Ablihi");
    page.press("escape");
    assert_eq!(surface(&mut page), None);
    wait_stored(&mut page, week.early, |stored| {
        stored.details.notes.as_deref() == Some("Ablihi")
    });
    page.close();
}

#[gpui::test]
fn quitting_says_which_time_the_mass_keeps(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-quit", read);
    let before = content(&mut page, week.early);
    open_early(&mut page);
    open_details(&mut page);
    retype(&mut page, TextSlot::Time, "sayo");
    let shell = page.shell.clone();
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    assert_eq!(
        description(&mut page),
        "The Mass stays at 06:00 (6:00 AM), because the time you typed can\u{2019}t be read. \
         Quitting discards it."
    );
    click(page.vcx, "button-Quit without saving");
    wait_quit(&mut page);
    assert_eq!(content(&mut page, week.early), before);
    page.close();
}

#[gpui::test]
fn a_mass_saved_elsewhere_while_text_is_typed_keeps_both(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-elsewhere", read);
    open_early(&mut page);
    open_details(&mut page);
    retype(&mut page, TextSlot::Notes, "Ihanda");
    let mut other = content(&mut page, week.early);
    other.details.presider = Some("Bishop Visitor".to_owned());
    save_elsewhere(&mut page, week.early, other.clone());
    page.vcx
        .executor()
        .advance_clock(Duration::from_millis(1100));
    wait_for(&mut page, "mass-details-failed");
    assert!(!page.present("mass-details-retry"));
    assert_eq!(text(&mut page, TextSlot::Notes), "Ihanda");
    assert_eq!(content(&mut page, week.early), other);
    page.press("escape");
    assert_eq!(surface(&mut page).as_deref(), Some(LEAVE_TITLE));
    page.close();
}

/// Ordo sets no least size, so this is far below what it is laid out for.
#[gpui::test]
fn mass_details_can_be_used_in_a_very_small_window(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-small", read);
    open_early(&mut page);
    open_details(&mut page);
    lay_out(&mut page, 600.0, 400.0, InterfaceScale::Percent200);
    let body = page.vcx.debug_bounds("overlay-body-Mass details");
    let body = body.expect("the body");
    assert!(body.left() >= px(0.0) && body.right() <= px(600.0));
    assert!(body.top() >= px(0.0) && body.bottom() <= px(400.0));
    assert!(body.size.height > px(0.0));

    retype(&mut page, TextSlot::Time, "7:30 AM");
    let time = page.vcx.debug_bounds("mass-details-time").expect("time");
    assert!(time.left() >= body.left() && time.right() <= body.right());
    assert!(time.top() < body.bottom() && time.bottom() > body.top());
    wait_saved(&mut page);
    let stored = content(&mut page, week.early).schedule.time;
    assert_eq!(stored, CivilTime::parse("07:30").expect("time"));
    page.press("escape");
    assert_eq!(surface(&mut page), None);
    page.close();
}

/// [`week`], once the Choir of the evening Mass is archived.
fn choir_archived(parish: &mut Parish<'_>) -> Week {
    let week = week(parish);
    let archived = parish.library.update(parish.cx, |store, cx| {
        let koro = store
            .library()
            .choirs()
            .find(|choir| choir.name() == "Koro San Roque")
            .expect("the Choir")
            .id();
        store.archive_choir(koro, cx)
    });
    let archived = parish.cx.foreground_executor().block_test(archived);
    archived.expect("archived");
    week
}

#[gpui::test]
fn an_archived_choir_stays_with_its_mass_and_is_not_offered_to_others(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-archived-choir", choir_archived);
    let held = content(&mut page, week.evening).details.choir;
    assert!(held.is_some());
    page.click("mass-row-All Saints-18:00");
    page.press("enter");
    open_details(&mut page);
    let archived = "button-Choir: Koro San Roque \u{b7} Archived";
    assert!(page.present(archived));

    pick(&mut page, archived, 0);
    wait_saved(&mut page);
    assert_eq!(content(&mut page, week.evening).details.choir, None);
    page.press("ctrl-z");
    wait_saved(&mut page);
    assert_eq!(content(&mut page, week.evening).details.choir, held);
    assert!(page.present(archived));
    page.press("escape");
    page.click("masses-plan-back");

    open_early(&mut page);
    open_details(&mut page);
    page.click("button-Choir: Not assigned");
    // Not assigned and the Youth Choir.
    assert!(page.present("choice-1"));
    assert!(!page.present("choice-2"));
    page.close();
}

#[gpui::test]
fn a_mass_whose_date_no_longer_fits_keeps_it_until_a_date_is_chosen(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-misfit", read);
    let before = content(&mut page, week.early).schedule;
    move_celebration(&mut page, &week);
    page.click("mass-row-All Saints-06:00");
    page.press("enter");
    open_details(&mut page);
    assert!(page.present("mass-details-mismatch"));

    retype(&mut page, TextSlot::Notes, "Ihanda");
    wait_saved(&mut page);
    let kept = content(&mut page, week.early);
    assert_eq!(kept.details.notes.as_deref(), Some("Ihanda"));
    assert_eq!(kept.schedule, before);
    assert!(page.present("mass-details-mismatch"));

    page.click("radio-mass-details-day-1");
    wait_saved(&mut page);
    let chosen = content(&mut page, week.early).schedule;
    assert_eq!(chosen.date, CivilDate::parse("2026-11-07").expect("date"));
    assert!(chosen.anticipated);
    assert_eq!(chosen.time, before.time);
    assert!(!page.present("mass-details-mismatch"));
    page.close();
}

/// A word that stands only in private notes.
const NOTED: &str = "sekretong";

/// Gives `plan` private notes.
fn note(parish: &mut Parish<'_>, plan: MassPlanId) {
    let executor = parish.cx.foreground_executor().clone();
    let read = parish.slot.with(|storage| storage.mass_plan(plan));
    let record = executor.block_test(read.expect("open")).expect("plan");
    let mut content = MassPlanContent::from(&record.plan);
    content.details.notes = Some(format!("{NOTED} pahinumdom"));
    let session = HistorySessionId::from_entity(fresh_entity());
    let parent = record.plan.revision();
    let saved = parish
        .slot
        .with(|storage| storage.save_mass_plan(plan, content, session, parent));
    executor.block_test(saved.expect("open")).expect("saved");
}

#[gpui::test]
fn private_notes_are_in_no_list_no_search_and_no_slide(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "details-private", |parish| {
        let week = read(parish);
        let past = parish.celebration("Twenty-ninth Sunday", "2026-10-18");
        let past = parish.plan(&past, at("08:00"));
        for plan in [week.early, week.late, past] {
            note(parish, plan);
        }
        parish.archive(PlanRecord::Plan(week.late));
        week
    });
    page.wait_checked();
    for tab in [Tab::Upcoming, Tab::History, Tab::Archive] {
        let groups = page.groups(tab);
        assert!(groups.iter().any(|group| !group.rows.is_empty()), "{tab:?}");
        assert!(!format!("{groups:?}").contains(NOTED), "{tab:?}");
        let rows = groups.iter().flat_map(|group| &group.rows);
        for row in rows {
            assert!(!row.accessible_name().contains(NOTED), "{tab:?}");
        }
    }
    page.click("masses-search");
    typed(&mut page, NOTED);
    for tab in [Tab::Upcoming, Tab::History, Tab::Archive] {
        assert!(page.titles(tab).is_empty(), "{tab:?}");
    }
    page.press("ctrl-a backspace");

    // Every Slide the congregation can be shown, from the title on.
    open_early(&mut page);
    let items = [
        "lead",
        "item-Una",
        "item-Salmo",
        "item-Ikaduha",
        "item-Yano",
    ];
    for item in items {
        page.click(&format!("outline-{item}"));
        let mut seen = wait_seen(&mut page, |seen| seen.0 == 1);
        loop {
            assert!(!seen.3.contains(NOTED), "{item}: {}", seen.3);
            let (at, count) = (seen.0, seen.1);
            if at == count {
                break;
            }
            page.click(NEXT);
            seen = wait_seen(&mut page, |seen| seen.0 == at + 1);
        }
    }
    open_details(&mut page);
    assert!(text(&mut page, TextSlot::Notes).contains(NOTED));
    assert!(content(&mut page, week.early).details.notes.is_some());
    page.close();
}
