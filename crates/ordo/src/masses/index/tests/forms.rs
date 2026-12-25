//! New Celebration, Edit details and Add Mass through the shell that hosts
//! them, over a real parish store.

use std::time::Duration;

use domain::{
    identity::{MassItemId, MassSectionId},
    mass_planning::{MassTemplateDraft, Requirement, TemplateItem, TemplateItemKind},
    mass_sections::default_sections,
};
use gpui::{TestAppContext, px, size};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{
    super::{Key, Tab},
    Opened, Parish, SAINTS, open, settle, week,
};
use crate::{shell::rail::Destination, songs::store::fresh_entity};

const ASKED: &str = "Discard what you typed?";

impl Parish<'_> {
    /// A stored Cebuano template with one required Song slot. The first one of
    /// its language is its fallback.
    fn template(&mut self, name: &str) {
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
        let draft = MassTemplateDraft::new(name, "Cebuano", sections);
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
fn surface(page: &mut Opened<'_>) -> Option<String> {
    page.shell.read_with(page.vcx, |shell, cx| {
        shell.overlays().top(cx).map(|title| title.to_string())
    })
}

/// Types into whatever holds the keyboard.
fn typed(page: &mut Opened<'_>, text: &str) {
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

/// Waits for something that follows a write's own answer.
fn wait_for(page: &mut Opened<'_>, selector: &str) {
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
        parish.template("Sunday Mass");
        parish.celebration("Christ the King", "2026-11-22");
    });
    let mass = "the 18:00 Mass of Christ the King on Sun 22 Nov 2026";

    page.click("add-first-mass-Christ the King");
    assert_eq!(surface(&mut page).as_deref(), Some("Add a Mass"));
    typed(&mut page, "6 pm");
    page.click("button-Create Mass plan");
    page.wait_toast(&format!("Added {mass}."));

    let rows = page.group(Tab::Upcoming, "Christ the King").rows;
    assert_eq!(rows.len(), 1);
    // The template's empty Song slot came with it.
    assert_eq!(rows[0].findings, Some(1));
    assert_eq!(page.focused(), Some(rows[0].key));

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

    page.source.fail_writes.set(true);
    page.click("button-Create Mass plan");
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
    typed(&mut page, "6");
    assert!(page.present("add-mass-same-time"));

    page.click("radio-add-mass-date-1");
    assert!(!page.present("add-mass-same-time"));
    page.click("button-Create Mass plan");
    assert_eq!(surface(&mut page).as_deref(), Some("Add another Mass"));
    assert_eq!(page.group(Tab::Upcoming, "All Saints").count, 3);

    page.click("button-Anticipated Mass of this Celebration");
    page.click("button-Create Mass plan");
    page.wait_toast("Added the 06:00 Mass of All Saints on Sat 31 Oct 2026.");

    let rows = page.group(Tab::Upcoming, "All Saints").rows;
    let early = rows
        .iter()
        .find(|row| row.time == "06:00" && row.anticipated);
    assert_eq!(page.focused(), early.map(|row| row.key));
    page.close();
}

#[gpui::test]
fn editing_details_confirms_and_names_the_masses_to_check(cx: &mut TestAppContext) {
    let (mut page, week) = open(cx, "forms-edit", week);
    page.choose(SAINTS, 1);
    assert_eq!(surface(&mut page).as_deref(), Some("Edit details"));
    page.press("ctrl-a");
    typed(&mut page, "2026-11-08");
    page.click("button-Save");

    assert_eq!(surface(&mut page).as_deref(), Some("Save these details?"));
    page.click("button-Save changes");
    page.wait_toast("Saved All Saints.");

    assert_eq!(surface(&mut page).as_deref(), Some("Check these Masses"));
    assert!(page.present("masses-check"));
    // No Mass moved.
    assert_eq!(
        page.times(Tab::Upcoming, "All Saints"),
        ["18:00", "06:00", "09:00"]
    );
    page.click("button-Done");
    assert_eq!(page.focused(), Some(Key::Celebration(week.all_saints)));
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
