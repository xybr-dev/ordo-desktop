//! The Parish's Default Presider and location in Add Mass (Decision 89).

use domain::{identity::CelebrationId, mass_planning::MassDefaults};
use gpui::{App, TestAppContext, Window};
use storage::SeenDefaults;

use super::{
    super::forms::{AddMassForm, Form},
    Opened, Tab,
    forms::{shown, surface, typed, wait_for},
    open, open_unread, settle,
};

/// Saves `presider` as the only Regular and Default Presider, and `location`,
/// behind the lists' back.
fn save_defaults(page: &mut Opened<'_>, presider: &str, location: &str) {
    let slot = page.slot.clone();
    let read = slot.with(|storage| storage.mass_defaults());
    let executor = page.vcx.foreground_executor();
    let before = executor.block_test(read.expect("open")).expect("read");
    let mut after = MassDefaults::default();
    after.add_presider(presider).expect("name");
    after.choose_default(Some(0)).expect("choose");
    after.set_location(Some(location)).expect("location");
    let seen = SeenDefaults::Read(before);
    let saved = slot.with(|storage| storage.replace_mass_defaults(seen, after));
    let executor = page.vcx.foreground_executor();
    executor.block_test(saved.expect("open")).expect("saved");
    page.reload();
}

/// The Presider and location of each Mass of `celebration`, by time.
fn held(page: &mut Opened<'_>, celebration: CelebrationId) -> Vec<(String, String, String)> {
    let masses = page.masses();
    masses.read_with(page.vcx, |masses, cx| {
        let plans = &masses.store.read(cx).records().plans;
        let mut held: Vec<_> = plans
            .plans_of(celebration)
            .map(|plan| {
                let details = plan.details();
                (
                    plan.schedule().time.to_string(),
                    details.presider.clone().unwrap_or_default(),
                    details.location.clone().unwrap_or_default(),
                )
            })
            .collect();
        held.sort();
        held
    })
}

/// Types the time into the open **Add Mass** form and saves it.
fn add_at(page: &mut Opened<'_>, time: &str) {
    shown(page);
    typed(page, time);
    page.press("enter");
}

fn mass(time: &str, presider: &str, location: &str) -> (String, String, String) {
    (time.to_owned(), presider.to_owned(), location.to_owned())
}

#[gpui::test]
fn a_new_mass_takes_the_defaults_of_that_moment_and_a_copy_keeps_its_sources(
    cx: &mut TestAppContext,
) {
    let (mut page, (saints, souls)) = open(cx, "defaults-new", |parish| {
        let saints = parish.celebration("All Saints", "2026-11-01");
        let souls = parish.celebration("All Souls", "2026-11-02");
        (saints.celebration.id(), souls.celebration.id())
    });
    save_defaults(&mut page, "Fr. First", "Main church");
    page.click("add-first-mass-All Souls");
    add_at(&mut page, "6 pm");
    let first = "the 18:00 Mass of All Souls on Mon 2 Nov 2026";
    page.wait_toast(&format!("Added {first}."));
    page.click("masses-plan-back");

    save_defaults(&mut page, "Fr. Second", "Chapel");
    page.click("add-mass-All Souls");
    add_at(&mut page, "7 pm");
    page.wait_toast("Added the 19:00 Mass of All Souls on Mon 2 Nov 2026.");
    page.click("masses-plan-back");

    page.choose(first, 2);
    assert_eq!(surface(&mut page).as_deref(), Some("Add another Mass"));
    typed(&mut page, "8 am");
    page.press("enter");
    wait_for(&mut page, "masses-copied");
    page.click("button-Done");
    assert_eq!(
        held(&mut page, souls),
        [
            mass("08:00", "Fr. First", "Main church"),
            mass("18:00", "Fr. First", "Main church"),
            mass("19:00", "Fr. Second", "Chapel"),
        ]
    );
    page.click("masses-plan-back");

    page.click("add-first-mass-All Saints");
    page.click("radio-add-mass-start-1");
    // The latest first: 19:00, then 18:00.
    page.click("radio-add-mass-source-1");
    in_form(&mut page, |form, window, cx| form.focus_time(window, cx));
    typed(&mut page, "6 pm");
    page.click("button-Reuse plan");
    wait_for(&mut page, "masses-copied");
    page.click("button-Done");
    assert_eq!(
        held(&mut page, saints),
        [mass("18:00", "Fr. First", "Main church")]
    );
    assert_eq!(page.titles(Tab::Upcoming), ["All Saints", "All Souls"]);
    page.close();
}

/// Does something to the open **Add Mass** form.
fn in_form(page: &mut Opened<'_>, act: impl FnOnce(&AddMassForm, &mut Window, &mut App)) {
    let masses = page.masses();
    page.vcx.update(|window, cx| {
        let Some(Form::AddMass(form)) = masses.read(cx).form.clone() else {
            panic!("no Add Mass form");
        };
        form.update(cx, |form, cx| act(form, window, cx));
    });
    settle(page.vcx);
}

#[gpui::test]
fn what_is_typed_over_a_default_is_saved_and_a_cleared_presider_stays_empty(
    cx: &mut TestAppContext,
) {
    let (mut page, souls) = open(cx, "defaults-typed", |parish| {
        let souls = parish.celebration("All Souls", "2026-11-02");
        souls.celebration.id()
    });
    save_defaults(&mut page, "Fr. First", "Main church");
    page.click("add-first-mass-All Souls");
    shown(&mut page);
    typed(&mut page, "6 pm");
    in_form(&mut page, |form, window, cx| {
        form.focus_presider(window, cx)
    });
    page.press("ctrl-a");
    typed(&mut page, "Fr. Visiting");
    page.press("enter");
    page.wait_toast("Added the 18:00 Mass of All Souls on Mon 2 Nov 2026.");
    page.click("masses-plan-back");

    page.click("add-mass-All Souls");
    shown(&mut page);
    typed(&mut page, "7 pm");
    in_form(&mut page, |form, window, cx| {
        form.focus_presider(window, cx)
    });
    page.press("ctrl-a backspace");
    page.press("enter");
    page.wait_toast("Added the 19:00 Mass of All Souls on Mon 2 Nov 2026.");

    assert_eq!(
        held(&mut page, souls),
        [
            mass("18:00", "Fr. Visiting", "Main church"),
            mass("19:00", "", "Main church"),
        ]
    );
    page.close();
}

#[gpui::test]
fn going_back_to_a_template_from_a_picked_plan_brings_the_defaults_back(cx: &mut TestAppContext) {
    let (mut page, (saints, souls)) = open(cx, "defaults-back", |parish| {
        let saints = parish.celebration("All Saints", "2026-11-01");
        let souls = parish.celebration("All Souls", "2026-11-02");
        (saints.celebration.id(), souls.celebration.id())
    });
    save_defaults(&mut page, "Fr. First", "Main church");
    page.click("add-first-mass-All Souls");
    add_at(&mut page, "6 pm");
    page.wait_toast("Added the 18:00 Mass of All Souls on Mon 2 Nov 2026.");
    page.click("masses-plan-back");
    save_defaults(&mut page, "Fr. Second", "Chapel");

    page.click("add-first-mass-All Saints");
    page.click("radio-add-mass-start-1");
    page.click("radio-add-mass-source-0");
    page.click("radio-add-mass-start-0");
    shown(&mut page);
    in_form(&mut page, |form, window, cx| form.focus_time(window, cx));
    typed(&mut page, "7 pm");
    page.press("enter");
    page.wait_toast("Added the 19:00 Mass of All Saints on Sun 1 Nov 2026.");

    assert_eq!(
        held(&mut page, souls),
        [mass("18:00", "Fr. First", "Main church")]
    );
    assert_eq!(
        held(&mut page, saints),
        [mass("19:00", "Fr. Second", "Chapel")]
    );
    page.close();
}

#[gpui::test]
fn a_mass_is_still_made_when_the_defaults_cant_be_read_and_the_form_says_so(
    cx: &mut TestAppContext,
) {
    let (mut page, souls) = open_unread(
        cx,
        "defaults-unread",
        |source| source.fail_defaults.set(true),
        |parish| {
            let souls = parish.celebration("All Souls", "2026-11-02");
            souls.celebration.id()
        },
    );
    page.wait_ready();
    page.click("add-first-mass-All Souls");
    assert!(page.present("add-mass-no-defaults"));
    add_at(&mut page, "6 pm");
    page.wait_toast("Added the 18:00 Mass of All Souls on Mon 2 Nov 2026.");
    assert_eq!(held(&mut page, souls), [mass("18:00", "", "")]);
    page.close();
}
