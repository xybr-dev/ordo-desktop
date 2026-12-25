//! Archive, Restore, Undo and **Delete permanently**.

use domain::mass_planning::PlanRecord;
use gpui::TestAppContext;

use super::*;
use crate::songs::lyrics::tests::dialog;

const EARLY: &str = "the 06:00 Mass of All Saints";

#[gpui::test]
fn archiving_a_plan_moves_it_to_archive_and_undo_brings_it_back(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-archive-plan", week);

    page.choose(EARLY, 0);
    page.wait_toast("Archived the 06:00 Mass of All Saints.");

    assert_eq!(page.times(Tab::Upcoming, "All Saints"), ["18:00", "09:00"]);
    assert_eq!(page.times(Tab::Archive, "All Saints"), ["06:00"]);
    assert_eq!(page.focused(), Some(Key::Plan(week.late)), "the next row");

    page.click("button-Undo");
    page.wait_toast("Restored the 06:00 Mass of All Saints.");

    assert_eq!(page.times(Tab::Upcoming, "All Saints").len(), 3);
    assert!(page.titles(Tab::Archive).is_empty());
    assert_eq!(page.focused(), Some(Key::Plan(week.early)));
    page.close();
}

#[gpui::test]
fn archiving_the_last_plan_of_a_group_keeps_focus_in_the_group(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-archive-last", week);

    page.choose("the 09:00 Mass of All Saints", 0);
    page.wait_toast("Archived the 09:00 Mass of All Saints.");

    assert_eq!(page.focused(), Some(Key::Plan(week.early)));
    page.close();
}

#[gpui::test]
fn archiving_a_celebration_says_how_many_masses_went_with_it(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-archive-celebration", week);

    page.choose("All Saints", 0);
    page.wait_toast("Archived All Saints and its 3 Masses.");

    assert_eq!(page.titles(Tab::Upcoming), ["All Souls"]);
    assert_eq!(page.times(Tab::Archive, "All Saints").len(), 3);
    assert_eq!(page.focused(), Some(Key::Celebration(week.all_souls)));

    page.click("button-Undo");
    page.wait_toast("Restored All Saints.");

    assert_eq!(page.titles(Tab::Upcoming), ["All Saints", "All Souls"]);
    assert_eq!(page.focused(), Some(Key::Celebration(week.all_saints)));
    page.close();
}

#[gpui::test]
fn archive_restores_a_celebration_and_undo_archives_it_again(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-restore", |parish| {
        let week = week(parish);
        parish.archive(PlanRecord::Celebration(week.all_saints));
    });
    page.tab(2);
    // Its plans come back only with it.
    let saints = page.group(Tab::Archive, "All Saints");
    let offered: Vec<&str> = saints.rows[0].actions.iter().map(|a| a.1).collect();
    assert_eq!(offered, ["Delete permanently\u{2026}"]);

    page.choose("All Saints", 0);
    page.wait_toast("Restored All Saints.");
    assert!(page.present("masses-none"));
    page.click("button-Undo");
    page.wait_toast("Archived All Saints.");

    assert_eq!(page.titles(Tab::Archive), ["All Saints"]);
    page.close();
}

#[gpui::test]
fn undo_does_nothing_once_the_record_has_changed(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-undo-changed", week);
    page.choose(EARLY, 0);
    page.wait_toast("Archived the 06:00 Mass of All Saints.");

    // Restored and archived again elsewhere, at another time.
    let record = PlanRecord::Plan(week.early);
    for write in [page.slot.unarchive(record), page.slot.archive(record)] {
        std::thread::sleep(Duration::from_millis(5));
        page.vcx
            .foreground_executor()
            .block_test(write)
            .expect("written");
    }
    page.click("button-Undo");
    page.wait_toast("Nothing was undone. It has changed since.");

    assert_eq!(page.times(Tab::Archive, "All Saints"), ["06:00"]);
    page.close();
}

#[gpui::test]
fn a_failed_write_is_reported_and_keeps_the_row(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "masses-write-fails", week);
    page.source.fail_writes.set(true);

    page.choose(EARLY, 0);
    page.wait_toast(
        "Couldn\u{2019}t save. The change couldn\u{2019}t be written to the parish database.",
    );

    assert_eq!(page.times(Tab::Upcoming, "All Saints").len(), 3);
    assert_eq!(page.focused(), Some(Key::Plan(week.early)));
    page.close();
}

/// Opens Archive with the 06:00 plan archived.
fn archived_early<'a>(cx: &'a mut TestAppContext, tag: &str) -> (Opened<'a>, Week) {
    let (mut page, week) = open(cx, tag, |parish| {
        let week = week(parish);
        parish.archive(PlanRecord::Plan(week.early));
        week
    });
    page.tab(2);
    (page, week)
}

fn description(page: &mut Opened<'_>) -> Option<String> {
    let said = page
        .shell
        .read_with(page.vcx, |shell, cx| shell.overlays().top_description(cx));
    said.map(|said| said.to_string())
}

/// Chooses **Delete permanently** for `name` and waits for the dialog.
fn ask_to_delete(page: &mut Opened<'_>, name: &str, at: usize) {
    page.choose(name, at);
    wait(page.vcx, |cx| present(cx, "button-Cancel"));
    settle(page.vcx);
}

#[gpui::test]
fn delete_permanently_says_what_goes_and_starts_on_cancel(cx: &mut TestAppContext) {
    let (mut page, _) = archived_early(cx, "masses-delete");

    ask_to_delete(&mut page, EARLY, 1);

    assert_eq!(
        dialog(&page.shell, page.vcx).as_deref(),
        Some("Delete the 06:00 Mass of All Saints permanently?")
    );
    assert_eq!(
        description(&mut page).as_deref(),
        Some(
            "This erases the 06:00 Mass of All Saints and its 1 revision. \
             This can\u{2019}t be undone."
        )
    );
    // The keyboard starts on Cancel.
    page.press("enter");
    assert_eq!(dialog(&page.shell, page.vcx), None);
    assert_eq!(page.times(Tab::Archive, "All Saints"), ["06:00"]);

    ask_to_delete(&mut page, EARLY, 1);
    page.click("button-Delete permanently");
    page.wait_toast("Deleted the 06:00 Mass of All Saints permanently.");

    assert_eq!(dialog(&page.shell, page.vcx), None);
    assert!(page.titles(Tab::Archive).is_empty());
    assert_eq!(page.times(Tab::Upcoming, "All Saints"), ["18:00", "09:00"]);
    page.close();
}

#[gpui::test]
fn a_failed_deletion_is_reported_in_the_dialog(cx: &mut TestAppContext) {
    let (mut page, _) = archived_early(cx, "masses-delete-fails");
    ask_to_delete(&mut page, EARLY, 1);
    page.source.fail_writes.set(true);

    page.click("button-Delete permanently");
    wait(page.vcx, |cx| present(cx, "masses-delete-failure"));

    assert_eq!(
        dialog(&page.shell, page.vcx).as_deref(),
        Some("Delete the 06:00 Mass of All Saints permanently?")
    );
    assert_eq!(page.times(Tab::Archive, "All Saints"), ["06:00"]);
    page.close();
}

#[gpui::test]
fn a_celebration_that_still_has_a_plan_says_why_it_stays(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "masses-delete-celebration", |parish| {
        let celebration = parish.celebration("All Saints", "2026-11-01");
        parish.plan(&celebration, at("06:00"));
        parish.archive(PlanRecord::Celebration(celebration.celebration.id()));
    });
    page.tab(2);
    let delete = |page: &mut Opened<'_>| {
        let saints = page.group(Tab::Archive, "All Saints");
        saints.actions[1].2.clone()
    };
    assert_eq!(
        delete(&mut page).reason().map(ToString::to_string),
        Some("Delete its Masses first".to_owned())
    );

    ask_to_delete(&mut page, EARLY, 0);
    page.click("button-Delete permanently");
    page.wait_toast("Deleted the 06:00 Mass of All Saints permanently.");

    assert!(delete(&mut page).is_available());
    ask_to_delete(&mut page, "All Saints", 1);
    page.click("button-Delete permanently");
    page.wait_toast("Deleted All Saints permanently.");
    assert!(page.present("masses-nothing"));
    page.close();
}
