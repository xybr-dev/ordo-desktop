//! New Celebration, Edit details and Add Mass through the shell that hosts
//! them, over a real parish store.

use std::{cell::Cell, time::Duration};

use domain::{
    identity::{HistorySessionId, MassItemId, MassSectionId},
    mass_planning::{
        MassTemplateDraft, ReadinessCause, Requirement, TemplateItem, TemplateItemKind,
        UnavailableReason,
    },
    mass_sections::default_sections,
};
use gpui::{Modifiers, TestAppContext, point, px, size};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{
    super::{Key, Tab, forms::Form},
    Opened, Parish, SAINTS, open, open_unread, settle, week,
};
use crate::{
    shell::{
        rail::Destination,
        tests::recovery_startup::{interrupted_session, use_projector},
    },
    songs::store::fresh_entity,
};

const ASKED: &str = "Discard what you typed?";
const AGAIN: &str = "review-Something was changed since you started. This is your change over what \
    is saved now.";

impl Parish<'_> {
    /// A stored template with one required Song slot. The first one of its
    /// language is its fallback.
    pub(super) fn template(&mut self, name: &str, language: &str) {
        let ids = std::array::from_fn(|_| MassSectionId::from_entity(fresh_entity()));
        let mut sections = default_sections::<TemplateItem>(ids).expect("sections");
        let kind = TemplateItemKind::SongSlot {
            moment: "Entrance".to_owned(),
        };
        let id = MassItemId::from_entity(fresh_entity());
        let item = TemplateItem::new(id, "Entrance Song", Requirement::Required, kind);
        sections
            .add_item(ids[0], 0, item.expect("item"))
            .expect("added");
        let draft = MassTemplateDraft::new(name, language, sections);
        let made = self
            .slot
            .with(|storage| storage.create_mass_template(draft))
            .expect("open");
        self.cx
            .foreground_executor()
            .block_test(made)
            .expect("template");
    }
}

/// The title of the topmost surface.
pub(super) fn surface(page: &mut Opened<'_>) -> Option<String> {
    page.shell.read_with(page.vcx, |shell, cx| {
        shell.overlays().top(cx).map(|title| title.to_string())
    })
}

/// Types into whatever holds the keyboard.
pub(super) fn typed(page: &mut Opened<'_>, text: &str) {
    page.vcx.simulate_input(text);
    settle(page.vcx);
}

fn go(page: &mut Opened<'_>, destination: Destination) {
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.open(destination, window, cx));
    });
    settle(page.vcx);
}

/// The template **Add Mass** shows, once the templates have been read.
pub(super) fn shown(page: &mut Opened<'_>) -> String {
    let masses = page.masses();
    for _ in 0..200 {
        page.vcx.run_until_parked();
        let shown = masses.read_with(page.vcx, |masses, cx| match &masses.form {
            Some(Form::AddMass(form)) => form.read(cx).template_shown(cx),
            _ => None,
        });
        if let Some(shown) = shown {
            settle(page.vcx);
            return shown;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("the templates were never read");
}

/// Takes choice `at` of the list behind `trigger`.
pub(super) fn pick(page: &mut Opened<'_>, trigger: &str, at: usize) {
    page.click(trigger);
    page.click(&format!("choice-{at}"));
}

/// Waits for something that follows a write's own answer.
pub(super) fn wait_for(page: &mut Opened<'_>, selector: &str) {
    for _ in 0..200 {
        page.vcx.run_until_parked();
        if page.present(selector) {
            settle(page.vcx);
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("{selector} never showed");
}

#[gpui::test]
fn a_new_celebration_is_saved_before_its_mass_is_added(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "forms-new", |_| {});
    assert!(page.present("masses-nothing-new"));

    page.click("header-new-celebration");
    assert_eq!(surface(&mut page).as_deref(), Some("New Celebration"));
    typed(&mut page, "2026-11-22");
    page.press("tab");
    typed(&mut page, "Christ the King");
    page.click("button-Next: add the Mass");
    page.wait_toast("Saved Christ the King.");

    assert_eq!(surface(&mut page).as_deref(), Some("Add a Mass"));
    assert_eq!(page.titles(Tab::Upcoming), ["Christ the King"]);
    page.close();
}

#[gpui::test]
fn after_saving_a_celebration_both_ways_to_its_first_mass_are_offered(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "forms-offer", week);
    page.press("ctrl-n");
    typed(&mut page, "2026-11-22");
    page.press("tab");
    typed(&mut page, "Christ the King");
    page.click("button-Next: add the Mass");
    page.wait_toast("Saved Christ the King.");

    // From a template first, then from an earlier plan.
    shown(&mut page);
    page.click("radio-add-mass-start-1");
    assert!(page.present("radio-add-mass-source-0"));
    page.close();
}

#[gpui::test]
fn a_past_celebration_saved_for_later_is_selected_in_history(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "forms-later", week);

    page.press("ctrl-n");
    typed(&mut page, "2026-10-01");
    page.press("tab");
    typed(&mut page, "Saint Therese");
    page.click("button-Do this later");
    page.wait_toast("Saved Saint Therese.");

    assert_eq!(surface(&mut page), None);
    let view = page
        .shell
        .read_with(page.vcx, |shell, cx| shell.local_view(cx));
    assert_eq!(view, Some("History"));
    let key = page.group(Tab::History, "Saint Therese").key;
    assert_eq!(page.focused(), Some(key));
    page.close();
}

#[gpui::test]
fn typed_text_is_asked_about_before_it_is_dropped(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "forms-discard", week);
    page.press("ctrl-n");
    page.press("escape");
    assert_eq!(surface(&mut page), None, "nothing typed, nothing asked");

    page.press("ctrl-n");
    typed(&mut page, "2026");
    page.press("escape");
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    page.press("enter");
    assert_eq!(surface(&mut page).as_deref(), Some("New Celebration"));

    go(&mut page, Destination::Library);
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    page.click("button-Discard");
    assert_eq!(surface(&mut page), None);
    let destination = page
        .shell
        .read_with(page.vcx, |shell, _| shell.destination());
    assert_eq!(destination, Destination::Library);

    page.press("ctrl-n");
    assert_eq!(surface(&mut page), None, "Ctrl+N belongs to Masses");
    go(&mut page, Destination::Masses);
    page.press("ctrl-n");
    typed(&mut page, "2026");
    let shell = page.shell.clone();
    let closed = page
        .vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.allow_close(window, cx)));
    settle(page.vcx);
    assert!(!closed);
    assert_eq!(surface(&mut page).as_deref(), Some("Quit Ordo?"));
    let said = page.shell.read_with(page.vcx, |shell, cx| {
        shell
            .overlays()
            .top_description(cx)
            .map(|text| text.to_string())
    });
    assert_eq!(
        said.as_deref(),
        Some("The new Celebration isn\u{2019}t saved. Quitting discards it.")
    );
    page.close();
}

#[gpui::test]
fn a_mass_from_the_recommended_template_is_selected_and_undo_takes_it_back(
    cx: &mut TestAppContext,
) {
    let (mut page, ()) = open(cx, "forms-add", |parish| {
        parish.template("Sunday Mass", "Cebuano");
        parish.celebration("Christ the King", "2026-11-22");
    });
    let mass = "the 18:00 Mass of Christ the King on Sun 22 Nov 2026";

    page.click("add-first-mass-Christ the King");
    assert_eq!(surface(&mut page).as_deref(), Some("Add a Mass"));
    typed(&mut page, "6 pm");
    assert_eq!(shown(&mut page), "Sunday Mass");
    page.click("button-Create Mass plan");
    page.wait_toast(&format!("Added {mass}."));

    let rows = page.group(Tab::Upcoming, "Christ the King").rows;
    assert_eq!(rows.len(), 1);
    // The template's empty Song slot came with it.
    let empty_slot = ReadinessCause::Unavailable(UnavailableReason::NothingChosen);
    assert!(page.causes(rows[0].key).contains(&empty_slot));

    // Pressed on the Mass's own page, which goes with the Mass.
    page.click("button-Undo");
    page.wait_toast(&format!("Removed {mass}."));
    assert!(page.group(Tab::Upcoming, "Christ the King").rows.is_empty());
    page.close();
}

#[gpui::test]
fn a_failed_save_keeps_what_was_typed_and_a_double_press_saves_once(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "forms-failed", week);
    page.choose(SAINTS, 0);
    assert_eq!(surface(&mut page).as_deref(), Some("Add another Mass"));
    typed(&mut page, "8:30");
    shown(&mut page);

    page.source.fail_writes.set(true);
    let gate = page.source.hold_writes();
    page.click("button-Create Mass plan");
    // There is no way out while the write may still be refused.
    page.click("button-Cancel");
    page.press("escape");
    assert_eq!(surface(&mut page).as_deref(), Some("Add another Mass"));
    drop(gate);
    wait_for(&mut page, "masses-form-error");
    assert_eq!(surface(&mut page).as_deref(), Some("Add another Mass"));

    page.source.fail_writes.set(false);
    let gate = page.source.hold_writes();
    page.click("button-Create Mass plan");
    page.click("button-Create Mass plan");
    drop(gate);
    page.wait_toast(&format!("Added the 08:30 Mass of {SAINTS}."));

    assert_eq!(
        page.times(Tab::Upcoming, "All Saints"),
        ["18:00", "06:00", "08:30", "09:00"]
    );
    page.close();
}

#[gpui::test]
fn the_evening_before_needs_anticipated_and_a_taken_time_is_named(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "forms-anticipated", week);
    page.click("add-mass-All Saints");
    typed(&mut page, "6 pm");
    shown(&mut page);
    assert!(!page.present("add-mass-same-time"));

    page.click("radio-add-mass-date-1");
    assert!(page.present("add-mass-same-time"));
    assert!(!page.present("add-mass-morning"));
    page.click("button-Create Mass plan");
    assert_eq!(surface(&mut page).as_deref(), Some("Add another Mass"));
    assert_eq!(page.group(Tab::Upcoming, "All Saints").count, 3);

    page.click("button-Anticipated Mass of this Celebration");
    page.click("button-Create Mass plan");
    page.wait_toast("Added the 18:00 Mass of All Saints on Sat 31 Oct 2026, No choir.");

    let rows = page.group(Tab::Upcoming, "All Saints").rows;
    let added = rows
        .iter()
        .find(|row| row.anticipated && row.choir.is_none());
    page.click("masses-plan-back");
    assert_eq!(page.focused(), added.map(|row| row.key));
    page.close();
}

#[gpui::test]
fn a_morning_the_evening_before_is_warned_of_and_a_new_date_is_confirmed_again(
    cx: &mut TestAppContext,
) {
    let (mut page, _) = open(cx, "forms-morning", week);
    page.click("add-first-mass-All Souls");
    typed(&mut page, "6");
    shown(&mut page);
    assert!(
        !page.present("add-mass-morning"),
        "a morning is usual on the day"
    );
    page.click("radio-add-mass-date-1");
    assert!(page.present("add-mass-morning"));

    page.click("button-Anticipated Mass of this Celebration");
    page.click("radio-add-mass-date-0");
    page.click("radio-add-mass-date-1");
    page.click("button-Create Mass plan");
    assert_eq!(surface(&mut page).as_deref(), Some("Add a Mass"));

    // A warning, not a refusal.
    page.click("button-Anticipated Mass of this Celebration");
    page.click("button-Create Mass plan");
    page.wait_toast("Added the 06:00 Mass of All Souls on Sun 1 Nov 2026.");
    page.close();
}

#[gpui::test]
fn the_template_follows_the_language_and_a_choice_made_by_hand_stays(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "forms-template", |parish| {
        parish.template("Sunday Mass", "Cebuano");
        parish.template("Feast Mass", "Cebuano");
        parish.template("Misa", "Tagalog");
        parish.celebration("Christ the King", "2026-11-22");
    });
    page.click("add-first-mass-Christ the King");
    typed(&mut page, "6 pm");
    assert_eq!(shown(&mut page), "Sunday Mass");
    // Languages are listed Cebuano, English, Tagalog.
    pick(&mut page, "button-Language: Cebuano", 2);
    assert_eq!(shown(&mut page), "Misa");
    pick(&mut page, "button-Language: Tagalog", 0);
    assert_eq!(shown(&mut page), "Sunday Mass");

    pick(
        &mut page,
        "button-Template: Sunday Mass \u{b7} Recommended",
        1,
    );
    assert_eq!(shown(&mut page), "Feast Mass");
    pick(&mut page, "button-Language: Cebuano", 2);
    assert_eq!(shown(&mut page), "Misa");
    pick(&mut page, "button-Language: Tagalog", 0);
    assert_eq!(shown(&mut page), "Feast Mass");

    pick(&mut page, "button-Template: Feast Mass", 2);
    assert_eq!(shown(&mut page), "No template: start empty");
    page.click("button-Create Mass plan");
    page.wait_toast("Added the 18:00 Mass of Christ the King on Sun 22 Nov 2026.");
    let rows = page.group(Tab::Upcoming, "Christ the King").rows;
    // No Song slot came with it.
    let empty_slot = ReadinessCause::Unavailable(UnavailableReason::NothingChosen);
    assert!(!page.causes(rows[0].key).contains(&empty_slot));
    page.close();
}

#[gpui::test]
fn an_outside_press_the_close_control_and_present_ask_about_typed_text(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "forms-ask", week);
    page.press("ctrl-n");
    typed(&mut page, "2026");

    page.vcx
        .simulate_click(point(px(20.0), px(500.0)), Modifiers::default());
    settle(page.vcx);
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    page.press("enter");

    page.click("button-Close");
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    page.press("enter");

    let shell = page.shell.clone();
    page.vcx
        .update(|window, cx| shell.update(cx, |shell, cx| shell.enter_presenter(window, cx)));
    settle(page.vcx);
    assert_eq!(surface(&mut page).as_deref(), Some(ASKED));
    let presenting = page
        .shell
        .read_with(page.vcx, |shell, _| shell.presenter().is_some());
    assert!(!presenting);
    page.close();
}

#[gpui::test]
fn a_save_that_ends_behind_a_recovered_presenter_leaves_it_the_keyboard(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "forms-recovered", week);
    page.press("ctrl-n");
    typed(&mut page, "22 Nov 2026");
    page.press("tab");
    typed(&mut page, "Christ the King");
    let gate = page.source.hold_writes();
    page.click("button-Next: add the Mass");

    use_projector(&page.shell, page.vcx);
    let shell = page.shell.clone();
    page.vcx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.finish_startup_recovery(interrupted_session(), window, cx);
        });
    });
    settle(page.vcx);
    let held = page.vcx.update(|window, cx| window.focused(cx));
    assert!(held.is_some());
    drop(gate);
    page.wait_toast("Saved Christ the King.");

    assert_eq!(surface(&mut page), None, "no Add Mass form");
    assert_eq!(page.vcx.update(|window, cx| window.focused(cx)), held);
    page.close();
}

#[gpui::test]
fn new_celebration_says_why_it_waits_while_the_lists_load(cx: &mut TestAppContext) {
    let held = Cell::new(None);
    let (mut page, ()) = open_unread(
        cx,
        "forms-loading",
        |source| held.set(Some(source.hold())),
        |_| {},
    );
    page.press("ctrl-n");
    assert_eq!(surface(&mut page), None);
    let said = "The Celebrations are still loading.".to_owned();
    assert!(page.toasts().contains(&said));
    // The button says it as well, and no line of the header comes or goes.
    let tab = page.vcx.debug_bounds("tab-3");
    page.click("header-new-celebration");
    assert_eq!(surface(&mut page), None);
    drop(held.take());
    page.wait_ready();
    assert_eq!(page.vcx.debug_bounds("tab-3"), tab, "the tabs stay put");
    page.close();
}

#[gpui::test]
fn a_mass_is_added_by_keyboard_alone_at_double_size(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "forms-keyboard", |_| {});
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);

    page.press("ctrl-n");
    typed(&mut page, "22 Nov 2026");
    page.press("tab");
    typed(&mut page, "Christ the King");
    page.press("enter");
    page.wait_toast("Saved Christ the King.");
    shown(&mut page);
    typed(&mut page, "6 pm");

    for selector in ["button-Create Mass plan", "button-Cancel"] {
        let bounds = page.vcx.debug_bounds(selector);
        let bounds = bounds.unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(bounds.bottom() <= px(768.0), "{selector} is cut off");
    }
    page.press("enter");
    page.wait_toast("Added the 18:00 Mass of Christ the King on Sun 22 Nov 2026.");
    page.close();
}

#[gpui::test]
fn details_changed_elsewhere_are_reviewed_again_and_kept(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "forms-stale", week);
    page.choose(SAINTS, 1);
    // Someone else saves first.
    let masses = page.masses();
    let (revision, mut details) = masses.read_with(page.vcx, |masses, cx| {
        let records = masses.store.read(cx).records();
        let found = records.plans.celebration(week.all_saints);
        let found = found.expect("All Saints");
        (found.revision(), found.details().clone())
    });
    details.title = "All Hallows".to_owned();
    let session = HistorySessionId::from_entity(fresh_entity());
    let saved = page
        .slot
        .with(|storage| storage.save_celebration(week.all_saints, details, session, revision));
    page.vcx
        .foreground_executor()
        .block_test(saved.expect("open"))
        .expect("saved");

    page.press("ctrl-a");
    typed(&mut page, "8 Nov 2026");
    page.click("button-Save");
    assert!(!page.present(AGAIN));
    page.click("button-Save changes");
    wait_for(&mut page, AGAIN);
    // Their title is kept under the new date, and nothing is saved yet.
    assert_eq!(surface(&mut page).as_deref(), Some("Save these details?"));
    assert!(!page.present("review-Title: from All Hallows to All Saints"));
    page.click("button-Save changes");
    page.wait_toast("Saved All Hallows.");
    let stored = masses.read_with(page.vcx, |masses, cx| {
        let records = masses.store.read(cx).records();
        let found = records.plans.celebration(week.all_saints);
        found.expect("All Saints").details().clone()
    });
    assert_eq!(stored.title, "All Hallows");
    assert_eq!(stored.date.to_string(), "2026-11-08");
    page.close();
}

#[gpui::test]
fn editing_details_names_the_masses_before_the_save_and_not_after(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "forms-edit", week);
    page.choose(SAINTS, 1);
    assert_eq!(surface(&mut page).as_deref(), Some("Edit details"));
    page.press("ctrl-a");
    typed(&mut page, "2026-11-08");
    page.click("button-Save");

    assert_eq!(surface(&mut page).as_deref(), Some("Save these details?"));
    assert!(page.present("review-mass"));
    assert!(page.present("review-Celebration date: from Sun 1 Nov 2026 to Sun 8 Nov 2026"));
    assert!(page.present("review-Its title Slide shows the new date."));
    for day in ["Sat 31 Oct 2026", "Sun 1 Nov 2026"] {
        let misfit = format!(
            "review-Its date, {day}, would not fit: a Mass is on the Celebration's date or the \
             day before. The Mass isn\u{2019}t moved."
        );
        assert!(page.present(&misfit), "{misfit}");
    }
    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");

    assert_eq!(surface(&mut page), None);
    // No Mass moved.
    assert_eq!(
        page.times(Tab::Upcoming, "All Saints"),
        ["18:00", "06:00", "09:00"]
    );
    assert_eq!(page.focused(), Some(Key::Celebration(week.all_saints)));
    page.close();
}

#[gpui::test]
fn the_review_says_when_a_date_would_fit_again(cx: &mut TestAppContext) {
    let (mut page, _) = open(cx, "forms-fits-again", week);
    page.choose(SAINTS, 1);
    page.press("ctrl-a");
    typed(&mut page, "2026-11-08");
    page.click("button-Save");
    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");

    page.choose("All Saints on Sun 8 Nov 2026", 1);
    page.press("ctrl-a");
    typed(&mut page, "2026-11-01");
    page.click("button-Save");
    for day in ["Sat 31 Oct 2026", "Sun 1 Nov 2026"] {
        let fits = format!("review-Its date, {day}, would fit the Celebration again.");
        assert!(page.present(&fits), "{fits}");
    }
    page.close();
}

#[gpui::test]
fn the_forms_keep_their_actions_in_reach_at_double_size(cx: &mut TestAppContext) {
    let (mut page, ()) = open(cx, "forms-scale", |_| {});
    page.vcx.simulate_resize(size(px(1366.0), px(768.0)));
    page.shell.update(page.vcx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.vcx);
    page.press("ctrl-n");

    for selector in [
        "button-Next: add the Mass",
        "button-Do this later",
        "button-Cancel",
    ] {
        let bounds = page.vcx.debug_bounds(selector);
        let bounds = bounds.unwrap_or_else(|| panic!("{selector} is drawn"));
        assert!(bounds.bottom() <= px(768.0), "{selector} is cut off");
    }
    page.close();
}
