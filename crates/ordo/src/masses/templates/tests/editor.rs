//! The Template Editor: opening it, autosave, Undo, conflicts and leaving.

use std::time::Duration;

use domain::mass_planning::MassTemplate;
use gpui::{Bounds, Modifiers, MouseButton, Pixels, Point, point};
use ui::environment::InterfaceScale;

use super::*;
use crate::{
    masses::templates::editor::applies_from_now,
    shell::{SAVE_GUARD_TITLE, tests::recovery_startup::use_projector},
};

/// Everything a template's sections hold, identities included.
fn content(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> MassTemplate {
    stored(shell, "Misa", cx)
}

fn titles(template: &MassTemplate) -> Vec<String> {
    let sections = template.sections().sections().iter();
    let items = sections.flat_map(|section| section.items());
    items.map(|item| item.title().to_owned()).collect()
}

fn open_editor(cx: &mut VisualTestContext) {
    click(cx, "template-edit-Misa");
    settle(cx);
    assert!(present(cx, "template-editor"));
}

fn editor_over<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
) -> (
    PathBuf,
    StorageSlot,
    Entity<ShellView>,
    &'a mut VisualTestContext,
) {
    let (dir, slot, shell, vcx) = parish(cx, tag, vec![draft("Misa", "Cebuano")]);
    open_editor(vcx);
    (dir, slot, shell, vcx)
}

/// The Add menu's choices, top to bottom.
const SONG_SLOT: usize = 0;
const READING_SLOT: usize = 1;
const HOLD: usize = 2;
const RESPONSE: usize = 3;

fn add(cx: &mut VisualTestContext, kind: usize) {
    click(cx, "button-Add");
    click(cx, format!("choice-{kind}").leak());
}

/// Waits until the header says so.
fn wait_saved(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(1100));
    wait(cx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "template-save-state-Saved")
    });
    settle(cx);
}

/// Waits until the editor has been left, which follows the save's own reply.
fn wait_left(cx: &mut VisualTestContext) {
    wait(cx, |cx| {
        cx.update(|window, _| window.refresh());
        !present(cx, "template-editor")
    });
    settle(cx);
}

/// Types a new name for **Silence**, and leaves it pending.
fn retitle(cx: &mut VisualTestContext, name: &str) {
    click(cx, "outline-item-Silence");
    press(cx, "f2");
    cx.simulate_input(name);
    cx.run_until_parked();
}

#[gpui::test]
fn edit_opens_the_template_and_back_returns_to_its_row(cx: &mut TestAppContext) {
    let drafts = vec![draft("Misa", "Cebuano"), draft("Other", "Cebuano")];
    let (dir, slot, shell, vcx) = parish(cx, "editor-open", drafts);
    open_editor(vcx);
    assert!(present(vcx, "outline-item-Entrance Song"));
    assert!(
        !present(vcx, "templates-new"),
        "New template belongs to the list"
    );
    click(vcx, "template-back");
    settle(vcx);
    assert!(!present(vcx, "template-editor"));
    let misa = stored(&shell, "Misa", vcx).id();
    assert!(focused(&shell, Some(misa), vcx));
    press(vcx, "enter");
    settle(vcx);
    assert!(present(vcx, "template-editor"), "Enter opens the row");
    click(vcx, "template-back");
    settle(vcx);
    choose(vcx, "Other", 0);
    assert!(present(vcx, "template-editor"), "the menu opens it too");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn archived_and_damaged_templates_say_why_they_cannot_be_edited(cx: &mut TestAppContext) {
    let fake = Fake::with(vec![draft("Misa", "Cebuano"), draft("Old", "Cebuano")]);
    let old = fake.id("Old");
    fake.library.borrow_mut().archive(old).expect("archive");
    *fake.damaged.borrow_mut() = vec![damaged(9, false)];
    let (shell, vcx) = over(cx, fake);
    click(vcx, "templates-show-archived");
    settle(vcx);
    let reason = |row: Row| {
        let (action, _, availability) = row.menu[0].clone();
        assert_eq!(action, RowAction::Edit);
        availability.reason().map(ToString::to_string)
    };
    assert_eq!(
        reason(row(&shell, "Old", vcx)).as_deref(),
        Some("Restore it first")
    );
    assert_eq!(
        reason(row(&shell, DAMAGED, vcx)).as_deref(),
        Some("This template can\u{2019}t be read")
    );
    assert_eq!(reason(row(&shell, "Misa", vcx)), None);
    assert!(!present(vcx, "template-edit-Old"));
    assert!(!present(
        vcx,
        "template-edit-Template that can\u{2019}t be read"
    ));
}

#[gpui::test]
fn a_change_saves_itself_and_its_toast_takes_it_back_exactly(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-add");
    let before = content(&shell, vcx);
    click(vcx, "outline-section-Introductory Rites");
    add(vcx, HOLD);
    wait_saved(vcx);
    vcx.simulate_input("Quiet");
    settle(vcx);
    press(vcx, "enter");
    wait_saved(vcx);
    assert_eq!(
        titles(&content(&shell, vcx)),
        ["Entrance Song", "Gospel", "Silence", "Quiet"]
    );
    click(vcx, "button-Undo");
    wait_saved(vcx);
    assert_eq!(content(&shell, vcx).sections(), before.sections());
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_song_slot_and_a_reading_slot_can_be_added_and_links_cannot(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-slots");
    click(vcx, "outline-section-After Mass");
    for kind in [SONG_SLOT, READING_SLOT] {
        add(vcx, kind);
        wait_saved(vcx);
        press(vcx, "enter");
    }
    let saved = content(&shell, vcx);
    let kinds: Vec<_> = saved.sections().sections()[5]
        .items()
        .iter()
        .map(|item| (item.title(), item.requirement(), item.kind()))
        .collect();
    assert!(matches!(
        kinds.as_slice(),
        [
            (
                "Song",
                Requirement::Required,
                TemplateItemKind::SongSlot { .. }
            ),
            (
                "Reading",
                Requirement::Required,
                TemplateItemKind::ReadingSlot { .. }
            )
        ]
    ));
    add(vcx, RESPONSE);
    click(vcx, "choice-4");
    settle(vcx);
    assert_eq!(titles(&content(&shell, vcx)).len(), 5);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn a_song_slot_starts_with_the_moment_of_the_section_it_is_added_to(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-moments");
    let cases = [
        (1, "Introductory Rites", "Entrance", false),
        (
            3,
            "Liturgy of the Eucharist",
            "Preparation of the Gifts",
            false,
        ),
        (4, "Concluding Rites", "Recessional", false),
        (5, "After Mass", "Entrance", true),
    ];
    for (at, section, moment, hinted) in cases {
        click(vcx, format!("outline-section-{section}").leak());
        add(vcx, SONG_SLOT);
        wait_saved(vcx);
        press(vcx, "enter");
        let saved = content(&shell, vcx);
        let added = saved.sections().sections()[at].items().last();
        let kind = TemplateItemKind::SongSlot {
            moment: moment.to_owned(),
        };
        assert_eq!(added.map(|item| item.kind()), Some(&kind), "{section}");
        assert_eq!(present(vcx, "item-moment-unchosen"), hinted, "{section}");
    }
    // Choosing one ends the hint.
    click(vcx, "item-moment-select");
    settle(vcx);
    click(vcx, "choice-2");
    wait_saved(vcx);
    assert!(!present(vcx, "item-moment-unchosen"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn ctrl_z_takes_back_one_typing_session_and_then_the_change_before(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-undo");
    let before = content(&shell, vcx);
    click(vcx, "outline-item-Gospel");
    press(vcx, "delete");
    wait_saved(vcx);
    retitle(vcx, "Qu");
    vcx.simulate_input("iet");
    assert!(present(vcx, "template-save-state-Saving\u{2026}"));
    press(vcx, "enter");
    wait_saved(vcx);
    assert_eq!(titles(&content(&shell, vcx)), ["Entrance Song", "Quiet"]);
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert_eq!(titles(&content(&shell, vcx)), ["Entrance Song", "Silence"]);
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert_eq!(content(&shell, vcx).sections(), before.sections());
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn pending_typing_is_written_on_back_on_another_tab_and_on_another_destination(
    cx: &mut TestAppContext,
) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-leave");
    for (name, leave) in [
        ("Back", "template-back"),
        ("Tab", "tab-0"),
        ("Away", "button-Library"),
    ] {
        if !present(vcx, "template-editor") {
            click(vcx, "button-Masses");
            click(vcx, "tab-3");
            settle(vcx);
            open_editor(vcx);
        }
        let was = titles(&content(&shell, vcx))[2].clone();
        click(vcx, format!("outline-item-{was}").leak());
        press(vcx, "f2");
        vcx.simulate_input(name);
        vcx.run_until_parked();
        click(vcx, leave);
        wait_left(vcx);
        assert_eq!(titles(&content(&shell, vcx))[2], name, "{leave}");
    }
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn pending_typing_is_written_when_ordo_closes(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-quit");
    retitle(vcx, "Last");
    shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "button-Quit")
    });
    settle(vcx);
    click(vcx, "button-Quit");
    wait(vcx, |cx| {
        let read = slot.with(|storage| storage.mass_templates()).expect("open");
        let list = cx.foreground_executor().block_test(read).expect("read");
        titles(&list.templates[0].template)[2] == "Last"
    });
    close(vcx, &slot, &dir);
}

/// The editor over a double whose writes fail, with a name typed.
fn failing(cx: &mut TestAppContext) -> (Rc<Fake>, Entity<ShellView>, &mut VisualTestContext) {
    let fake = Fake::with(vec![draft("Misa", "Cebuano")]);
    let (shell, vcx) = over(cx, fake.clone());
    open_editor(vcx);
    fake.fail_writes.set(true);
    retitle(vcx, "Quiet");
    press(vcx, "enter");
    vcx.executor().advance_clock(Duration::from_millis(1100));
    settle(vcx);
    assert!(present(vcx, "template-save-state-Couldn't save"));
    (fake, shell, vcx)
}

#[gpui::test]
fn a_failed_save_stays_visible_and_try_again_writes_it(cx: &mut TestAppContext) {
    let (fake, shell, vcx) = failing(cx);
    click(vcx, "outline-item-Gospel");
    press(vcx, "delete");
    settle(vcx);
    assert!(
        toasts(&shell, vcx)
            .iter()
            .any(|toast| toast == "Retry the save before changing the outline.")
    );
    fake.fail_writes.set(false);
    click(vcx, "template-retry");
    wait_saved(vcx);
    assert_eq!(
        titles(&content(&shell, vcx)),
        ["Entrance Song", "Gospel", "Quiet"]
    );
}

#[gpui::test]
fn leaving_with_a_failed_save_asks_on_back_tab_destination_and_quit(cx: &mut TestAppContext) {
    let (_, shell, vcx) = failing(cx);
    for leave in ["template-back", "tab-0", "button-Library"] {
        click(vcx, leave);
        settle(vcx);
        assert_eq!(
            dialog(&shell, vcx).as_deref(),
            Some(SAVE_GUARD_TITLE),
            "{leave}"
        );
        click(vcx, "button-Keep editing");
        settle(vcx);
        assert!(present(vcx, "template-editor"), "{leave}");
        assert!(present(vcx, "outline-item-Quiet"), "{leave}");
    }
    shell.read_with(vcx, |shell, cx| {
        assert_eq!(shell.destination(), Destination::Masses);
        assert_eq!(shell.local_view(cx), Some("Templates"));
    });
    shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
    settle(vcx);
    click(vcx, "button-Quit");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some(SAVE_GUARD_TITLE));
    shell.read_with(vcx, |shell, _| assert!(!shell.quit_confirmed()));
    click(vcx, "button-Keep editing");
    settle(vcx);

    click(vcx, "button-Library");
    settle(vcx);
    click(vcx, "button-Leave without saving");
    settle(vcx);
    shell.read_with(vcx, |shell, _| {
        assert_eq!(shell.destination(), Destination::Library);
    });
    assert_eq!(
        titles(&content(&shell, vcx)),
        ["Entrance Song", "Gospel", "Silence"]
    );
}

#[gpui::test]
fn quit_over_the_save_question_adds_no_second_one(cx: &mut TestAppContext) {
    let (_, shell, vcx) = failing(cx);
    click(vcx, "template-back");
    settle(vcx);
    shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
    settle(vcx);
    click(vcx, "button-Quit");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some(SAVE_GUARD_TITLE));

    click(vcx, "button-Leave without saving");
    settle(vcx);
    assert_eq!(dialog(&shell, vcx), None);
    assert!(!present(vcx, "template-editor"));
    shell.read_with(vcx, |shell, _| assert!(!shell.quit_confirmed()));
}

#[gpui::test]
fn quit_from_the_presenter_does_not_ask_about_a_failed_save(cx: &mut TestAppContext) {
    let (_, shell, vcx) = failing(cx);
    use_projector(&shell, vcx);
    shell.update_in(vcx, |shell, window, cx| shell.enter_presenter(window, cx));
    wait(vcx, |cx| {
        shell.read_with(cx, |shell, _| shell.presenter().is_some())
    });
    settle(vcx);
    shell.update_in(vcx, |shell, window, cx| shell.allow_close(window, cx));
    settle(vcx);
    click(vcx, "button-Quit");
    wait(vcx, |cx| {
        shell.read_with(cx, |shell, _| shell.quit_confirmed())
    });
    assert_eq!(dialog(&shell, vcx), None);
}

#[gpui::test]
fn retry_from_the_leave_dialog_writes_and_leaves(cx: &mut TestAppContext) {
    let (fake, shell, vcx) = failing(cx);
    click(vcx, "tab-0");
    settle(vcx);
    fake.fail_writes.set(false);
    click(vcx, "button-Retry save");
    settle(vcx);
    shell.read_with(vcx, |shell, cx| {
        assert_eq!(shell.local_view(cx), Some("Upcoming"));
    });
    assert_eq!(titles(&content(&shell, vcx))[2], "Quiet");
}

#[gpui::test]
fn a_newer_revision_is_not_overwritten_and_the_operator_is_told(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-conflict");
    let held = content(&shell, vcx);
    let mut newer = storage::MassTemplateContent::from(&held);
    newer.name = "Misa".to_owned();
    newer.details.purpose = Some("Changed elsewhere".to_owned());
    let write = slot
        .with(|storage| {
            let session = domain::identity::HistorySessionId::from_entity(fresh_entity());
            storage.save_mass_template(held.id(), newer, session, held.revision())
        })
        .expect("open");
    vcx.foreground_executor().block_test(write).expect("saved");
    retitle(vcx, "Mine");
    press(vcx, "enter");
    vcx.executor().advance_clock(Duration::from_millis(1100));
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "template-conflict")
    });
    settle(vcx);
    assert!(!present(vcx, "template-retry"));
    assert_eq!(titles(&content(&shell, vcx))[2], "Silence");
    click(vcx, "outline-item-Gospel");
    press(vcx, "delete");
    settle(vcx);
    let told = toasts(&shell, vcx);
    assert!(
        told.iter()
            .any(|toast| toast.starts_with("This template was changed elsewhere"))
    );
    assert!(
        !told.iter().any(|toast| toast.starts_with("Retry the save")),
        "{told:?}"
    );
    click(vcx, "button-Reload template");
    settle(vcx);
    assert!(present(vcx, "outline-item-Silence"));
    assert!(!present(vcx, "template-conflict"));
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_editor_stays_inside_1366_by_768_at_200_percent(cx: &mut TestAppContext) {
    let long = draft(
        "Sunday and Solemnity Mass in Cebuano for the whole parish",
        "Cebuano",
    );
    let name = long.name.clone();
    let (dir, slot, shell, vcx) = parish(cx, "editor-narrow", vec![long]);
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    shell.read_with(vcx, |shell, _| {
        let scale = shell.environment().preferences().scale;
        assert_eq!(scale, InterfaceScale::Percent200);
    });
    click(vcx, format!("template-edit-{name}").leak());
    settle(vcx);
    for selector in [
        "template-open-Outline",
        "template-open-Template details",
        "template-item-pane",
    ] {
        let bounds = vcx.debug_bounds(selector).expect("drawn");
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
        assert!(bounds.top() < px(768.0), "{selector} is below the window");
    }
    open_outline(vcx);
    for selector in [
        "template-back",
        "template-save-state-Saved",
        "outline",
        "button-Add",
    ] {
        let bounds = vcx.debug_bounds(selector).expect("drawn");
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
        assert!(bounds.top() < px(768.0), "{selector} is below the window");
    }
    let at = vcx.debug_bounds("outline").expect("drawn");
    assert!(
        at.bottom() <= px(768.0),
        "the outline scrolls inside itself"
    );
    for selector in ["template-header", "outline-item-Silence"] {
        let bounds = vcx.debug_bounds(selector).expect("drawn");
        assert!(bounds.right() <= px(1366.0), "{selector} is cut off");
    }
    assert!(at.size.height > px(300.0), "rows stay readable: {at:?}");
    close(vcx, &slot, &dir);
}

/// Waits until the stored titles are these.
fn wait_titles(shell: &Entity<ShellView>, expected: &[&str], cx: &mut VisualTestContext) {
    wait(cx, |cx| titles(&content(shell, cx)) == expected);
}

/// Deletes or moves **Gospel** and takes the toast's **Undo** while the save
/// is still running.
fn undo_while_saving(cx: &mut TestAppContext, keys: &str) {
    let fake = Fake::with(vec![draft("Misa", "Cebuano")]);
    let (shell, vcx) = over(cx, fake.clone());
    open_editor(vcx);
    let before = content(&shell, vcx);
    let held = fake.hold();
    click(vcx, "outline-item-Gospel");
    press(vcx, keys);
    settle(vcx);
    click(vcx, "button-Undo");
    settle(vcx);
    assert!(present(vcx, "template-save-state-Saving\u{2026}"));
    *fake.hold_writes.borrow_mut() = None;
    drop(held);
    wait_titles(&shell, &["Entrance Song", "Gospel", "Silence"], vcx);
    wait_saved(vcx);
    assert_eq!(content(&shell, vcx).sections(), before.sections());
}

#[gpui::test]
fn a_toasts_undo_waits_for_the_save_of_a_delete(cx: &mut TestAppContext) {
    undo_while_saving(cx, "delete");
}

#[gpui::test]
fn a_toasts_undo_waits_for_the_save_of_a_move(cx: &mut TestAppContext) {
    undo_while_saving(cx, "alt-down");
}

#[gpui::test]
fn a_toasts_undo_is_refused_after_another_edit(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-refused");
    click(vcx, "outline-item-Gospel");
    press(vcx, "delete");
    wait_saved(vcx);
    retitle(vcx, "Quiet");
    press(vcx, "enter");
    wait_saved(vcx);
    click(vcx, "button-Undo");
    settle(vcx);
    let told = toasts(&shell, vcx);
    assert!(
        told.iter()
            .any(|toast| toast.starts_with("Nothing was undone")),
        "{told:?}"
    );
    assert_eq!(titles(&content(&shell, vcx)), ["Entrance Song", "Quiet"]);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn after_a_toasts_undo_the_keyboard_is_back_in_the_outline(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-focus");
    click(vcx, "outline-item-Gospel");
    press(vcx, "delete");
    wait_saved(vcx);
    click(vcx, "button-Undo");
    wait_titles(&shell, &["Entrance Song", "Gospel", "Silence"], vcx);
    wait_saved(vcx);
    // The keyboard is on Gospel again.
    press(vcx, "delete");
    wait_saved(vcx);
    assert_eq!(titles(&content(&shell, vcx)), ["Entrance Song", "Silence"]);

    let labels = |vcx: &mut VisualTestContext| {
        let template = content(&shell, vcx);
        let sections = template.sections().sections().iter();
        sections.map(|s| s.label().to_owned()).collect::<Vec<_>>()
    };
    let before = labels(vcx);
    click(vcx, "button-Actions for After Mass");
    press(vcx, "end enter");
    wait_saved(vcx);
    assert_eq!(labels(vcx).len(), before.len() - 1);
    click(vcx, "button-Undo");
    wait_saved(vcx);
    assert_eq!(labels(vcx), before);
    // The keyboard is on the row the removal left it on, above After Mass.
    press(vcx, "end alt-up");
    wait_saved(vcx);
    assert_ne!(labels(vcx), before);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn two_renames_are_two_undo_steps(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-renames");
    retitle(vcx, "First");
    press(vcx, "enter");
    settle(vcx);
    press(vcx, "f2");
    vcx.simulate_input("Second");
    press(vcx, "enter");
    wait_saved(vcx);
    assert_eq!(titles(&content(&shell, vcx))[2], "Second");
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert_eq!(titles(&content(&shell, vcx))[2], "First");
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_add_menu_stays_inside_the_window_at_1366_by_768_and_200_percent(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_at(cx, "editor-add-narrow", true);
    click(vcx, "button-Add");
    settle(vcx);
    let menu = at(vcx, "selection-list");
    assert!(
        menu.left() >= px(0.0)
            && menu.top() >= px(0.0)
            && menu.right() <= px(1366.0)
            && menu.bottom() <= px(768.0),
        "the menu leaves the window: {menu:?}"
    );
    // Esc closes the menu and leaves the slideover.
    press(vcx, "escape");
    settle(vcx);
    assert!(!present(vcx, "choice-0"));
    assert!(present(vcx, "outline"));
    // The keyboard is on **Add** again; Hold is the third choice.
    press(vcx, "enter");
    press(vcx, "down down enter");
    settle(vcx);
    wait(vcx, |cx| titles(&content(&shell, cx)).len() == 4);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn the_open_menu_leaves_the_marked_place_uncovered(cx: &mut TestAppContext) {
    let mut long = draft("Misa", "Cebuano");
    let section = long.sections.sections()[0].id();
    for n in 0..25 {
        let id = MassItemId::from_entity(fresh_entity());
        let title = format!("Pause {n}");
        let item = TemplateItem::new(id, &title, Requirement::Always, TemplateItemKind::Hold);
        let item = item.expect("item");
        long.sections.add_item(section, 3, item).expect("added");
    }
    for (tag, template) in [("first", draft("Misa", "Cebuano")), ("far", long)] {
        let tag = format!("editor-uncovered-{tag}");
        let (dir, slot, _, vcx) = parish(cx, &tag, vec![template]);
        vcx.simulate_resize(size(px(1366.0), px(768.0)));
        open_editor(vcx);
        click(vcx, "button-Add");
        settle(vcx);
        let (menu, place) = (at(vcx, "selection-list"), at(vcx, "outline-place"));
        let view = at(vcx, "outline-scroller");
        assert!(!place.intersects(&menu), "{place:?} is under {menu:?}");
        assert!(
            place.top() >= view.top() && place.bottom() <= view.bottom(),
            "{place:?} is out of view {view:?}"
        );
        close(vcx, &slot, &dir);
    }
}

#[gpui::test]
fn a_toasts_undo_selects_what_came_back(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "editor-selects-back");
    assert!(
        present(vcx, "item-section-Before Mass"),
        "the first section"
    );
    click(vcx, "outline-item-Gospel");
    press(vcx, "delete");
    wait_saved(vcx);
    click(vcx, "button-Undo");
    wait_titles(&shell, &["Entrance Song", "Gospel", "Silence"], vcx);
    wait_saved(vcx);
    click(vcx, "button-Add");
    settle(vcx);
    assert!(present(vcx, "selection-heading-Below Gospel"));
    close(vcx, &slot, &dir);
}

/// Opens the outline where it has no room of its own, as at 200%.
fn open_outline(cx: &mut VisualTestContext) {
    click(cx, "template-open-Outline");
    settle(cx);
}

/// The editor over one template, at 100% or at 200% on 1366 by 768, its
/// outline on screen.
fn editor_at<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
    large: bool,
) -> (
    PathBuf,
    StorageSlot,
    Entity<ShellView>,
    &'a mut VisualTestContext,
) {
    let (dir, slot, shell, vcx) = parish(cx, tag, vec![draft("Misa", "Cebuano")]);
    if large {
        vcx.simulate_resize(size(px(1366.0), px(768.0)));
        press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
        settle(vcx);
    }
    open_editor(vcx);
    if large {
        open_outline(vcx);
    }
    (dir, slot, shell, vcx)
}

fn at(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    let selector: &'static str = selector.to_owned().leak();
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

/// Starts dragging `from` and rests the pointer on `to`.
fn hold(cx: &mut VisualTestContext, from: &str, to: Point<Pixels>) {
    let start = at(cx, from).center();
    let held = Some(MouseButton::Left);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        start + point(px(12.0), px(12.0)),
        held,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(to, held, Modifiers::default());
    settle(cx);
}

fn release(cx: &mut VisualTestContext, to: Point<Pixels>) {
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    settle(cx);
}

fn upper(bounds: Bounds<Pixels>) -> Point<Pixels> {
    point(bounds.center().x, bounds.top() + px(3.0))
}

fn lower(bounds: Bounds<Pixels>) -> Point<Pixels> {
    point(bounds.center().x, bounds.bottom() - px(3.0))
}

#[gpui::test]
fn the_add_choices_share_a_left_edge_and_their_reasons_stay_in_the_menu(cx: &mut TestAppContext) {
    for large in [false, true] {
        let tag = if large { "add-edges-200" } else { "add-edges" };
        let (dir, slot, _, vcx) = editor_at(cx, tag, large);
        click(vcx, "button-Add");
        settle(vcx);
        let left = at(vcx, "choice-0").left();
        for kind in 0..5 {
            let choice = at(vcx, &format!("choice-{kind}"));
            assert_eq!(choice.left(), left, "choice {kind} at {large}");
        }
        let menu = at(vcx, "selection-list");
        let (name, reason) = (at(vcx, "choice-muted-4"), at(vcx, "choice-unavailable"));
        assert!(reason.right() <= menu.right(), "{reason:?} leaves {menu:?}");
        assert_eq!(reason.left(), name.left(), "the reason is under its name");
        close(vcx, &slot, &dir);
    }
}

#[gpui::test]
fn a_drag_shows_where_it_would_land_clear_of_its_label(cx: &mut TestAppContext) {
    for large in [false, true] {
        let tag = if large { "drag-mark-200" } else { "drag-mark" };
        let (dir, slot, _, vcx) = editor_at(cx, tag, large);
        let entrance = at(vcx, "outline-item-Entrance Song");
        let to = upper(entrance);
        // At 200% the third item is below the window.
        let item = if large { "Gospel" } else { "Silence" };
        hold(vcx, &format!("outline-item-{item}"), to);
        let line = at(vcx, "outline-landing-line");
        assert!(line.top() <= entrance.top() && line.bottom() >= entrance.top());
        assert_eq!(line.size.width, entrance.size.width);
        let label = at(vcx, "outline-drag-label");
        assert!(
            label.left() > to.x && label.top() > to.y,
            "{label:?} covers {to:?}"
        );
        // A header with items: the line is after the last of them.
        let header = at(vcx, "outline-section-Before Mass");
        vcx.simulate_mouse_move(
            header.center(),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
        settle(vcx);
        if !large {
            assert!(
                !present(vcx, "outline-landing-line"),
                "Silence is last already"
            );
        }
        release(vcx, point(px(2.0), px(2.0)));
        if !large {
            hold(vcx, "outline-item-Entrance Song", header.center());
            let (line, last) = (
                at(vcx, "outline-landing-line"),
                at(vcx, "outline-item-Silence"),
            );
            assert!(line.top() <= last.bottom() && line.bottom() >= last.bottom());
            release(vcx, point(px(2.0), px(2.0)));
        }
        // An empty section is marked as a whole.
        let last = at(vcx, "outline-section-After Mass");
        if last.bottom() <= at(vcx, "outline-scroller").bottom() {
            hold(vcx, "outline-item-Silence", last.center());
            let mark = at(vcx, "outline-landing-section");
            assert!(mark.top() <= last.top() && mark.bottom() > last.bottom());
            assert!(!present(vcx, "outline-landing-line"));
            release(vcx, point(px(2.0), px(2.0)));
        } else {
            assert!(large, "After Mass is in view at 100%");
        }
        // So is a closed one.
        click(vcx, "button-Collapse Before Mass");
        let closed = at(vcx, "outline-section-Before Mass");
        let next = at(vcx, "outline-section-After Mass");
        if next.bottom() <= at(vcx, "outline-scroller").bottom() {
            click(vcx, "button-Expand Before Mass");
            hold(vcx, "outline-grip-After Mass", upper(closed));
            let line = at(vcx, "outline-landing-line");
            assert!(line.top() <= closed.top() && line.bottom() >= closed.top());
            release(vcx, point(px(2.0), px(2.0)));
        }
        if !large {
            // And an item held over a closed one.
            click(vcx, "button-Collapse After Mass");
            let shut = at(vcx, "outline-section-After Mass");
            hold(vcx, "outline-item-Silence", shut.center());
            let mark = at(vcx, "outline-landing-section");
            assert!(mark.top() <= shut.top() && mark.bottom() >= shut.bottom());
            release(vcx, point(px(2.0), px(2.0)));
        }
        close(vcx, &slot, &dir);
    }
}

#[gpui::test]
fn after_a_drop_the_moved_item_is_selected_and_has_the_keyboard(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "drag-selects");
    click(vcx, "outline-item-Gospel");
    let to = upper(at(vcx, "outline-item-Entrance Song"));
    hold(vcx, "outline-item-Silence", to);
    release(vcx, to);
    wait_titles(&shell, &["Silence", "Entrance Song", "Gospel"], vcx);
    wait_saved(vcx);
    press(vcx, "delete");
    wait_titles(&shell, &["Entrance Song", "Gospel"], vcx);
    wait_saved(vcx);
    let to = lower(at(vcx, "outline-item-Gospel"));
    hold(vcx, "outline-item-Entrance Song", to);
    release(vcx, to);
    wait_titles(&shell, &["Gospel", "Entrance Song"], vcx);
    wait_saved(vcx);
    // Add puts a new item after the selected one.
    add(vcx, HOLD);
    wait_titles(&shell, &["Gospel", "Entrance Song", "Hold"], vcx);
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn removing_from_a_rows_menu_leaves_undo_working_at_once(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = editor_over(cx, "menu-remove");
    let before = content(&shell, vcx);
    // The keyboard is on another row than the one whose menu is used.
    click(vcx, "outline-item-Silence");
    click(vcx, "button-Actions for Gospel");
    press(vcx, "end enter");
    wait_titles(&shell, &["Entrance Song", "Silence"], vcx);
    wait_saved(vcx);
    press(vcx, "ctrl-z");
    wait_titles(&shell, &["Entrance Song", "Gospel", "Silence"], vcx);
    wait_saved(vcx);
    click(vcx, "button-Actions for After Mass");
    press(vcx, "end enter");
    wait_saved(vcx);
    press(vcx, "ctrl-z");
    wait_saved(vcx);
    assert_eq!(content(&shell, vcx).sections(), before.sections());
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn renaming_keeps_the_field_beside_the_count_and_the_row_its_height(cx: &mut TestAppContext) {
    for large in [false, true] {
        let tag = if large {
            "rename-row-200"
        } else {
            "rename-row"
        };
        let (dir, slot, _, vcx) = editor_at(cx, tag, large);
        for (row, name) in [
            ("outline-section-Before Mass", "Before Mass"),
            ("outline-item-Entrance Song", "Entrance Song"),
        ] {
            // Both rows are in view at 200%: the first section and its
            // first item.
            click(vcx, "outline-section-Before Mass");
            if name == "Entrance Song" {
                press(vcx, "down");
                settle(vcx);
            }
            let before = at(vcx, row);
            press(vcx, "f2");
            settle(vcx);
            let field = at(vcx, "outline-name-field");
            let menu = at(vcx, &format!("button-Actions for {name}"));
            let now = at(vcx, row);
            assert_eq!(now.size.height, before.size.height, "{row} {large}");
            assert!(field.right() <= menu.left(), "{field:?} covers {menu:?}");
            assert!(
                field.left() >= now.left() && field.top() >= now.top(),
                "{field:?} leaves {now:?}"
            );
            assert!(field.bottom() <= now.bottom(), "{field:?} leaves {now:?}");
            if row.contains("section") {
                let count = at(vcx, &format!("outline-count-{name}"));
                assert!(field.right() <= count.left(), "{field:?} covers {count:?}");
            }
            press(vcx, "escape");
            settle(vcx);
        }
        close(vcx, &slot, &dir);
    }
}

#[gpui::test]
fn a_save_that_fails_late_opens_no_dialog_over_the_presenter(cx: &mut TestAppContext) {
    let fake = Fake::with(vec![draft("Misa", "Cebuano")]);
    let (shell, vcx) = over(cx, fake.clone());
    use_projector(&shell, vcx);
    open_editor(vcx);
    retitle(vcx, "Quiet");
    fake.fail_writes.set(true);
    let held = fake.hold();
    click(vcx, "button-Themes");
    settle(vcx);
    click(vcx, "button-Present");

    drop(held);
    settle(vcx);
    assert_eq!(dialog(&shell, vcx), None);
    assert!(shell.read_with(vcx, |shell, _| shell.presenter_mode().is_presenter()));
}

#[gpui::test]
fn the_banner_counts_the_plans_made_or_gives_no_number(cx: &mut TestAppContext) {
    let fake = Fake::with(vec![draft("Misa", "Cebuano")]);
    let (_shell, vcx) = over(cx, fake.clone());
    for (made, said) in [
        (None, "template-plans-made-"),
        (Some(0), "template-plans-made-0"),
        (Some(3), "template-plans-made-3"),
    ] {
        fake.made.set(made);
        open_editor(vcx);
        assert!(present(vcx, said), "{made:?}");
        // A template has no title Cue.
        assert!(!present(vcx, "outline-lead"));
        click(vcx, "template-back");
        settle(vcx);
    }
}

#[test]
fn the_banner_says_how_many_plans_were_made_from_the_template() {
    let from_now = "Changes here apply to Mass plans created from now on.";
    for (made, already) in [
        (
            None,
            "Plans already made from this template don\u{2019}t change.",
        ),
        (Some(0), "No plan has been made from this template yet."),
        (
            Some(1),
            "The 1 plan already made from this template doesn\u{2019}t change.",
        ),
        (
            Some(3),
            "The 3 plans already made from this template don\u{2019}t change.",
        ),
    ] {
        assert_eq!(applies_from_now(made), format!("{from_now} {already}"));
    }
}
