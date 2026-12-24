//! The Template Editor: opening it, autosave, Undo, conflicts and leaving.

use std::time::Duration;

use domain::mass_planning::MassTemplate;
use ui::environment::InterfaceScale;

use super::*;
use crate::shell::SAVE_GUARD_TITLE;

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
    click(vcx, "button-Add");
    click(vcx, "button-Hold");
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
    for label in ["button-Song slot", "button-Reading slot"] {
        click(vcx, "button-Add");
        click(vcx, label);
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
    click(vcx, "button-Add");
    click(vcx, "button-Response sequence");
    click(vcx, "button-General Presentation");
    settle(vcx);
    assert_eq!(titles(&content(&shell, vcx)).len(), 5);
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
    // The keyboard is on Silence; Gospel is the row above.
    press(vcx, "up delete");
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
fn the_add_panel_stays_reachable_at_1366_by_768_and_200_percent(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "editor-add-narrow", vec![draft("Misa", "Cebuano")]);
    vcx.simulate_resize(size(px(1366.0), px(768.0)));
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    open_editor(vcx);
    // The keyboard is on the first section; Enter chooses it.
    press(vcx, "enter");
    click(vcx, "button-Add");
    settle(vcx);
    let pane = vcx.debug_bounds("outline").expect("drawn");
    let panel = vcx.debug_bounds("outline-add-panel").expect("drawn");
    assert!(
        panel.top() < pane.bottom(),
        "the panel is in view when it opens"
    );
    // From Add: the section choice, then the five offers, Hold last.
    press(vcx, "tab tab tab tab tab tab");
    settle(vcx);
    let hold = vcx.debug_bounds("button-Hold").expect("drawn");
    let view = vcx.debug_bounds("outline-scroller").expect("drawn");
    assert!(
        hold.top() >= view.top() && hold.bottom() <= view.bottom() && view.bottom() <= px(768.0),
        "Hold is out of reach at {hold:?} in {pane:?}"
    );
    press(vcx, "enter");
    settle(vcx);
    wait(vcx, |cx| titles(&content(&shell, cx)).len() == 4);
    close(vcx, &slot, &dir);
}
