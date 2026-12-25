//! Restoring while other things happen, and what History does at its edges.

use domain::{
    mass_planning::{Requirement, TemplateItem, TemplateItemKind},
    revisions::RevisionKind,
};
use gpui::{Pixels, Size};
use storage::MassTemplateRevision;

use super::*;

/// A Fake holding `Misa` and its History: an earlier version, which had a
/// purpose, then optionally a damaged one, then the current one.
fn with_history(damaged_between: bool) -> Rc<Fake> {
    let fake = Fake::with(vec![draft("Misa", "Cebuano")]);
    let id = fake.id("Misa");
    let (head, current) = {
        let library = fake.library.borrow();
        let template = library.template(id).expect("template");
        (template.revision(), MassTemplateContent::from(template))
    };
    let mut earlier = current.clone();
    earlier.details.purpose = Some("Sundays".to_owned());
    let entry = |id, millis, content, kind| {
        let at = Timestamp::from_millis(millis);
        MassTemplateHistoryEntry {
            id,
            created_at: Some(at),
            revision: Ok(MassTemplateRevision {
                content,
                parent: None,
                kind,
                session: None,
                restored_from: None,
                created_at: at,
            }),
        }
    };
    let fresh = || RevisionId::from_entity(fresh_entity());
    let mut versions = vec![entry(fresh(), 1, earlier, RevisionKind::Creation)];
    if damaged_between {
        let id = fresh();
        versions.push(MassTemplateHistoryEntry {
            id,
            created_at: None,
            revision: Err(StorageError::RevisionIntegrity { id }),
        });
    }
    versions.push(entry(head, 2, current, RevisionKind::Edit));
    *fake.versions.borrow_mut() = versions;
    fake
}

fn pick(cx: &mut VisualTestContext, selector: &'static str) {
    click(cx, selector);
    settle(cx);
}

/// Opens the comparison of the earlier version and confirms restoring it.
fn confirm_earlier(cx: &mut VisualTestContext) {
    pick(cx, "history-session-1");
    pick(cx, "history-revision-1-0");
    pick(cx, "button-Restore this version");
    pick(cx, "button-Restore entire template");
}

#[gpui::test]
fn typing_while_a_restore_is_written_says_the_latest_changes_are_not_saved(
    cx: &mut TestAppContext,
) {
    let fake = with_history(false);
    let (shell, vcx) = over(cx, fake.clone());
    pick(vcx, "template-edit-Misa");
    pick(vcx, "template-history");
    let gate = fake.hold();
    confirm_earlier(vcx);
    for _ in 0..4 {
        if dialog(&shell, vcx).is_none() {
            break;
        }
        press(vcx, "escape");
        settle(vcx);
    }
    click(vcx, "outline-item-Silence");
    press(vcx, "f2");
    vcx.simulate_input("Quiet");
    press(vcx, "enter");
    drop(gate);
    wait_toast(
        &shell,
        "The version was restored, but your latest changes aren\u{2019}t saved. Reload template \
         shows the restored version.",
        vcx,
    );
    assert!(present(vcx, "outline-item-Quiet"), "the edit is kept");
}

#[gpui::test]
fn a_second_press_while_a_restore_is_written_sends_nothing_more(cx: &mut TestAppContext) {
    let fake = with_history(false);
    let (_shell, vcx) = over(cx, fake.clone());
    choose(vcx, "Misa", 4);
    let gate = fake.hold();
    confirm_earlier(vcx);
    pick(vcx, "button-Restore entire template");
    assert_eq!(fake.restores.get(), 1);
    drop(gate);
    settle(vcx);
}

#[gpui::test]
fn an_answer_that_arrives_after_history_closed_opens_nothing(cx: &mut TestAppContext) {
    let fake = with_history(false);
    let (gate, shut) = async_channel::bounded::<()>(1);
    *fake.hold_history.borrow_mut() = Some(shut);
    let (shell, vcx) = over(cx, fake.clone());
    choose(vcx, "Misa", 4);
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("History"));
    press(vcx, "escape");
    settle(vcx);
    drop(gate);
    settle(vcx);
    assert_eq!(dialog(&shell, vcx), None);
    assert!(!present(vcx, "history-list"));
}

#[gpui::test]
fn a_damaged_version_opens_no_comparison_and_the_others_still_do(cx: &mut TestAppContext) {
    let (shell, vcx) = over(cx, with_history(true));
    choose(vcx, "Misa", 4);
    pick(vcx, "history-session-1");
    pick(vcx, "history-revision-1-0");
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("History"));
    pick(vcx, "history-session-2");
    pick(vcx, "history-revision-2-0");
    assert_eq!(dialog(&shell, vcx).as_deref(), Some("Compare version"));
}

#[gpui::test]
fn a_refused_undo_says_that_nothing_was_undone(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-undo-stale", vec![draft("Misa", "Cebuano")]);
    let id = stored(&shell, "Misa", vcx).id();
    change(vcx, &slot, id, |content| {
        content.details.purpose = Some("Sundays".to_owned());
    });
    choose(vcx, "Misa", 4);
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "history-session-1")
    });
    confirm_earlier(vcx);
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "button-Undo")
    });
    change(vcx, &slot, id, |content| {
        content.details.purpose = Some("Feasts".to_owned());
    });
    pick(vcx, "button-Undo");
    wait_toast(
        &shell,
        "Nothing was undone: the template changed after the restore.",
        vcx,
    );
    close(vcx, &slot, &dir);
}

#[gpui::test]
fn collapsing_a_section_writes_nothing(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-collapse", vec![draft("Misa", "Cebuano")]);
    vcx.simulate_resize(size(px(1920.0), px(1400.0)));
    let before = stored(&shell, "Misa", vcx).revision();
    pick(vcx, "template-edit-Misa");
    pick(vcx, "button-Collapse all");
    vcx.executor().advance_clock(Duration::from_millis(1100));
    settle(vcx);
    let read = slot
        .with(|storage| storage.mass_template_history(stored_id(&shell, vcx)))
        .expect("open");
    let history = vcx.foreground_executor().block_test(read).expect("history");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, before);
    close(vcx, &slot, &dir);
}

fn stored_id(shell: &Entity<ShellView>, cx: &mut VisualTestContext) -> MassTemplateId {
    stored(shell, "Misa", cx).id()
}

const DESK: Size<Pixels> = Size {
    width: px(1366.0),
    height: px(768.0),
};

#[gpui::test]
fn a_long_comparison_scrolls_by_keyboard_on_1366_by_768_at_200_percent(cx: &mut TestAppContext) {
    let (dir, slot, shell, vcx) = parish(cx, "history-long", vec![draft("Misa", "Cebuano")]);
    let id = stored(&shell, "Misa", vcx).id();
    change(vcx, &slot, id, |content| {
        let section = content.sections.sections()[0].id();
        for at in 0..30 {
            let item = TemplateItem::new(
                MassItemId::from_entity(fresh_entity()),
                &format!("Pause {at}"),
                Requirement::Always,
                TemplateItemKind::Hold,
            )
            .expect("item");
            content.sections.add_item(section, at, item).expect("added");
        }
    });
    vcx.simulate_resize(DESK);
    press(vcx, "ctrl-= ctrl-= ctrl-= ctrl-=");
    settle(vcx);
    for _ in 0..40 {
        if focused(&shell, Some(id), vcx) {
            break;
        }
        press(vcx, "tab");
    }
    press(vcx, "tab tab enter");
    settle(vcx);
    press(vcx, "end enter");
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "history-session-1")
    });
    press(vcx, "end right down enter");
    wait(vcx, |cx| {
        cx.update(|window, _| window.refresh());
        present(cx, "template-change-30")
    });
    settle(vcx);
    let shown = |cx: &mut VisualTestContext, selector: &'static str| {
        let line = cx.debug_bounds(selector).expect("drawn");
        line.top() >= px(0.0) && line.bottom() <= DESK.height
    };
    assert!(!shown(vcx, "template-change-30"));
    press(vcx, "end");
    settle(vcx);
    assert!(shown(vcx, "template-change-30"));
    press(vcx, "home");
    settle(vcx);
    assert!(shown(vcx, "template-change-0"));
    close(vcx, &slot, &dir);
}

/// Saves a change behind the page's back.
fn change(
    cx: &mut VisualTestContext,
    slot: &StorageSlot,
    id: MassTemplateId,
    change: impl FnOnce(&mut MassTemplateContent),
) {
    let read = slot
        .with(|storage| storage.mass_template(id))
        .expect("open");
    let record = cx.foreground_executor().block_test(read).expect("read");
    let mut content = MassTemplateContent::from(&record.template);
    change(&mut content);
    let session = HistorySessionId::from_entity(fresh_entity());
    let expected = record.template.revision();
    let written = slot
        .with(|storage| storage.save_mass_template(id, content, session, expected))
        .expect("open");
    cx.foreground_executor().block_test(written).expect("saved");
}
