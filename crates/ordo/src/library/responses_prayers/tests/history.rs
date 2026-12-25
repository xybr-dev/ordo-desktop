//! The History of a Response or prayer, through the shell and a real parish
//! store.

use std::rc::Rc;

use domain::identity::{HistorySessionId, ResponseEntryId};
use gpui::{TestAppContext, px, size};
use presentation::state::LiveState;
use storage::ResponseEntryHistoryEntry;
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{
    Page, Unreadable, content,
    editing::{Scripted, end_presentation, first, named, response, two_entries},
    open, press, settle,
};
use crate::{
    edit_session::SaveState,
    library::responses_prayers::editor::Slot,
    shell::tests::recovery_startup::use_projector,
    songs::{
        choirs::tests::{click, present, wait},
        lyrics::tests::{entity, toasts},
    },
};

impl Page<'_> {
    fn history_of(&mut self, id: ResponseEntryId) -> Vec<ResponseEntryHistoryEntry> {
        let read = self.slot.with(|storage| storage.response_entry_history(id));
        self.cx
            .foreground_executor()
            .block_test(read.expect("open"))
            .expect("history")
    }

    /// Renames the entry behind the page's back.
    fn rename_stored(&mut self, id: ResponseEntryId, name: &str) {
        let head = self.history_of(id).last().expect("a head").id;
        let session = HistorySessionId::from_entity(entity(99));
        let renamed = self
            .slot
            .with(|storage| storage.rename_response_entry(id, name.to_owned(), session, head));
        self.cx
            .foreground_executor()
            .block_test(renamed.expect("open"))
            .expect("renamed");
    }

    fn show_history(&mut self, id: ResponseEntryId) {
        let browser = self.browser();
        browser.update_in(self.cx, |browser, window, cx| {
            browser.show_history(id, window, cx);
        });
        settle(self.cx);
    }

    /// Opens the comparison of the creation revision, in the second row.
    fn compare_creation(&mut self) {
        self.wait_dialog("History");
        self.wait_present("history-session-1");
        self.click("history-session-1");
        self.click("history-revision-1-0");
        self.wait_present("entry-change-0");
    }

    fn restore_it(&mut self) {
        self.click("button-Restore this version");
        self.click("button-Restore entire entry");
    }

    /// Leaves History and its comparison, however many surfaces are open.
    fn leave_history(&mut self) {
        for _ in 0..4 {
            if self.dialog().is_none() {
                return;
            }
            press(self.cx, "escape");
        }
        panic!("History stayed open: {:?}", self.dialog());
    }

    /// Waits for the toast an answered restore leaves.
    fn wait_restored(&mut self) {
        wait(self.cx, |cx| {
            settle(cx);
            present(cx, "button-Undo")
        });
    }

    /// An entry with an earlier version to go back to, through a store whose
    /// writes can be held.
    fn scripted_history(&mut self) -> (ResponseEntryId, Rc<Scripted>) {
        self.cx.simulate_resize(size(px(1600.0), px(1400.0)));
        let id = self.id_of("Amen");
        self.rename_stored(id, "Renamed");
        let source = Scripted::over(self, 0);
        self.use_source(source.clone());
        let browser = self.browser();
        wait(self.cx, |cx| {
            settle(cx);
            browser.read_with(cx, |browser, _| browser.entry(id).is_some())
        });
        self.click("row-Renamed");
        (id, source)
    }

    fn is_live(&mut self) -> bool {
        self.shell.read_with(self.cx, |shell, cx| {
            let presenter = shell.presenter().expect("the Presenter is open");
            presenter.read(cx).engine().state().live() == LiveState::Live
        })
    }

    /// Waits for the editor to show `text` in `slot`.
    #[track_caller]
    fn wait_text(&mut self, slot: Slot, text: &str) {
        let browser = self.browser();
        let mut seen = None;
        for _ in 0..400 {
            settle(self.cx);
            let editor = browser.read_with(self.cx, |browser, _| browser.editor());
            let input = editor
                .and_then(|editor| editor.read_with(self.cx, |editor, _| editor.input_of(slot)));
            seen = input.map(|input| self.cx.update(|_, cx| input.value(cx).to_string()));
            if seen.as_deref() == Some(text) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the editor never showed {text:?}, it showed {seen:?}");
    }
}

#[gpui::test]
fn a_sitting_is_one_entry_and_restoring_it_can_be_undone(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-restore", &two_entries(), &[]);
    page.cx.simulate_resize(size(px(1600.0), px(1400.0)));
    page.click("row-Amen");
    let id = page.id_of("Amen");
    page.replace(Slot::Response(first()), "Amen, amen.");
    page.wait_saved();
    page.replace(Slot::Name, "Great Amen");
    page.wait_stored(|stored| named(stored, "Great Amen").is_some());
    page.wait_saved();

    page.click("reusable-history");
    page.compare_creation();
    assert_eq!(page.dialog().as_deref(), Some("Compare version"));
    assert_eq!(page.history_of(id).len(), 3, "looking changes nothing");
    page.restore_it();
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "Amen."));
    wait(page.cx, |cx| {
        settle(cx);
        present(cx, "button-Undo")
    });
    assert_eq!(page.dialog(), None, "both surfaces closed");
    assert_eq!(page.history_of(id).len(), 4);
    page.wait_text(Slot::Response(first()), "Amen.");

    click(page.cx, "button-Undo");
    page.wait_stored(|stored| {
        named(stored, "Great Amen").is_some_and(|e| response(e) == "Amen, amen.")
    });
    page.wait_text(Slot::Response(first()), "Amen, amen.");

    page.focus_text(Slot::Response(first()));
    page.cx.simulate_keystrokes("ctrl-z");
    settle(page.cx);
    assert_eq!(page.text(Slot::Response(first())), "Amen, amen.");
    assert_eq!(page.history_of(id).len(), 5);
    page.close();
}

#[gpui::test]
fn words_still_being_typed_are_written_before_history_opens(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-flush", &two_entries(), &[]);
    page.click("row-Amen");
    let id = page.id_of("Amen");
    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("Mine.");

    page.show_history(id);
    page.wait_dialog("History");
    let stored = page.stored_contents();
    assert_eq!(named(&stored, "Amen").map(response), Some("Mine."));
    page.close();
}

#[gpui::test]
fn a_failed_save_stops_history_in_words(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-failed", &two_entries(), &[]);
    let source = Scripted::over(&page, usize::MAX);
    page.use_source(source);
    page.click("row-Amen");
    let saving = page.saving();
    page.replace(Slot::Response(first()), "Mine.");
    wait(page.cx, |cx| {
        settle(cx);
        cx.update(|_, cx| saving.state(cx)) == SaveState::CouldntSave
    });

    page.click("reusable-history");
    page.wait_toast("History wasn\u{2019}t opened. Couldn\u{2019}t save. Retry the save first.");
    assert_eq!(page.dialog(), None);
    assert_eq!(page.text(Slot::Response(first())), "Mine.");
    page.close();
}

#[gpui::test]
fn a_late_save_opens_no_history_over_the_presenter(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-late", &two_entries(), &[]);
    use_projector(&page.shell, page.cx);
    let source = Scripted::over(&page, 0);
    page.use_source(source.clone());
    page.click("row-Amen");
    let id = page.id_of("Amen");
    let held = source.hold();
    page.replace(Slot::Response(first()), "Mine.");
    page.show_history(id);
    page.click("button-Present");

    drop(held);
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "Mine."));
    let shell = page.shell.clone();
    assert!(shell.read_with(page.cx, |shell, _| shell.presenter_mode().is_presenter()));
    assert_eq!(page.dialog(), None);
    end_presentation(&mut page);
    page.close();
}

#[gpui::test]
fn a_damaged_entry_is_recovered_from_its_history(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-damaged", &two_entries(), &[]);
    page.cx.simulate_resize(size(px(1600.0), px(1400.0)));
    let id = page.id_of("Amen");
    page.rename_stored(id, "Renamed");
    page.use_source(Rc::new(Unreadable(page.slot.clone(), id)));
    let browser = page.browser();
    wait(page.cx, |cx| {
        settle(cx);
        browser.read_with(cx, |browser, _| !browser.listing().damaged.is_empty())
    });
    browser.update_in(page.cx, |browser, window, cx| {
        browser.choose(id, window, cx)
    });
    settle(page.cx);

    page.click("button-History");
    page.compare_creation();
    page.restore_it();
    page.wait_stored(|stored| named(stored, "Amen").is_some());
    wait(page.cx, |cx| {
        settle(cx);
        browser.read_with(cx, |browser, _| browser.listing().damaged.is_empty())
    });
    settle(page.cx);
    assert!(
        page.cx
            .update(|window, cx| browser.read(cx).row_is_focused(id, window))
    );
    assert_eq!(page.history_of(id).len(), 3);
    page.close();
}

#[gpui::test]
fn an_archived_entry_has_history_and_refuses_a_restore_in_words(cx: &mut TestAppContext) {
    let entries = [("Amen", content(None, "Amen."))];
    let mut page = open(cx, "history-archived", &entries, &[]);
    page.cx.simulate_resize(size(px(1600.0), px(1400.0)));
    let id = page.id_of("Amen");
    page.rename_stored(id, "Renamed");
    let archived = page.slot.with(|storage| storage.archive_response_entry(id));
    page.cx
        .foreground_executor()
        .block_test(archived.expect("open"))
        .expect("archived");
    let slot = page.slot.clone();
    page.use_source(Rc::new(slot));
    let browser = page.browser();
    wait(page.cx, |cx| {
        settle(cx);
        browser.read_with(cx, |browser, _| {
            browser.listing().entries.iter().any(|entry| entry.archived)
        })
    });
    page.click("button-Show archived");
    page.click("row-Renamed");

    page.click("reusable-history");
    page.compare_creation();
    // The note, then when the current one was saved, then the rename.
    assert!(present(page.cx, "entry-change-2"));
    assert!(!present(page.cx, "button-Restore this version"));
    assert_eq!(page.history_of(id).len(), 2);
    page.close();
}

#[gpui::test]
fn a_change_that_arrived_meanwhile_is_refused_and_nothing_is_written(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-stale", &two_entries(), &[]);
    page.cx.simulate_resize(size(px(1600.0), px(1400.0)));
    page.click("row-Amen");
    let id = page.id_of("Amen");
    page.rename_stored(id, "Renamed");

    page.show_history(id);
    page.compare_creation();
    page.rename_stored(id, "Renamed again");
    page.restore_it();
    wait(page.cx, |cx| {
        settle(cx);
        present(cx, "two-stage-refusal")
    });
    assert_eq!(page.history_of(id).len(), 3);
    assert_eq!(page.dialog().as_deref(), Some("Compare version"));
    assert!(toasts(&page.shell, page.cx).is_empty());
    page.close();
}

#[gpui::test]
fn ctrl_z_straight_after_a_restore_brings_nothing_back(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-ctrl-z", &two_entries(), &[]);
    let (id, _) = page.scripted_history();

    page.click("reusable-history");
    page.compare_creation();
    page.restore_it();
    page.wait_restored();
    press(page.cx, "ctrl-z");
    page.wait_text(Slot::Name, "Amen");
    press(page.cx, "ctrl-z");

    assert_eq!(page.history_of(id).len(), 3);
    assert!(named(&page.stored_contents(), "Amen").is_some());
    page.close();
}

#[gpui::test]
fn undoing_a_restore_after_newer_typing_is_refused_and_keeps_it(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-undo-late", &two_entries(), &[]);
    let (_, _source) = page.scripted_history();

    page.click("reusable-history");
    page.compare_creation();
    page.restore_it();
    page.wait_restored();
    page.wait_text(Slot::Response(first()), "Amen.");
    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("Newer.");
    click(page.cx, "button-Undo");

    page.wait_toast("Nothing was undone: the entry changed after the restore.");
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "Newer."));
    assert_eq!(page.text(Slot::Response(first())), "Newer.");
    page.close();
}

#[gpui::test]
fn words_typed_while_a_restore_is_unanswered_are_kept(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-typing", &two_entries(), &[]);
    let (id, source) = page.scripted_history();
    page.click("reusable-history");
    page.compare_creation();

    let held = source.hold();
    page.restore_it();
    page.leave_history();
    page.replace(Slot::Response(first()), "Mine.");
    drop(held);

    page.wait_toast(
        "History changed the entry while you were typing, so your latest words aren\u{2019}t \
         saved.",
    );
    assert_eq!(page.text(Slot::Response(first())), "Mine.");
    assert!(present(page.cx, "button-Discard my changes and reload"));
    assert_eq!(page.history_of(id).len(), 3);
    page.click("button-Discard my changes and reload");
    page.wait_text(Slot::Response(first()), "Amen.");
    page.close();
}

#[gpui::test]
fn escape_and_a_second_press_after_confirming_restore_once(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-twice", &two_entries(), &[]);
    let (id, source) = page.scripted_history();
    page.click("reusable-history");
    page.compare_creation();

    let held = source.hold();
    page.restore_it();
    if present(page.cx, "button-Restore entire entry") {
        page.click("button-Restore entire entry");
    }
    page.leave_history();
    drop(held);

    page.wait_restored();
    page.wait_text(Slot::Name, "Amen");
    assert_eq!(page.history_of(id).len(), 3);
    page.close();
}

#[gpui::test]
fn a_restore_answered_under_the_presenter_leaves_it_the_keyboard(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-answered-late", &two_entries(), &[]);
    use_projector(&page.shell, page.cx);
    let (_, source) = page.scripted_history();
    page.click("reusable-history");
    page.compare_creation();

    let held = source.hold();
    page.restore_it();
    page.leave_history();
    page.click("button-Present");
    page.click("primary-action");
    drop(held);
    settle(page.cx);

    assert_eq!(page.dialog(), None);
    page.cx.simulate_keystrokes("space");
    settle(page.cx);
    assert!(page.is_live());
    end_presentation(&mut page);
    page.close();
}

#[gpui::test]
fn history_works_by_keyboard_on_1366_by_768_at_200_percent(cx: &mut TestAppContext) {
    let mut page = open(cx, "history-keys", &two_entries(), &[]);
    let id = page.id_of("Greeting");
    page.rename_stored(id, "Greetings");
    page.use_source(Rc::new(page.slot.clone()));
    let browser = page.browser();
    wait(page.cx, |cx| {
        settle(cx);
        browser.read_with(cx, |browser, _| browser.entry(id).is_some())
    });
    // The last row, so that the entry's page is the next stop. Clicked before
    // the text grows, which can put it off the window.
    page.click("row-Greetings");
    let screen = size(px(1366.0), px(768.0));
    page.cx.simulate_resize(screen);
    let shell = page.shell.clone();
    shell.update(page.cx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.cx);

    for _ in 0..4 {
        press(page.cx, "tab");
        press(page.cx, "enter");
        if page.dialog().is_some() {
            break;
        }
    }
    page.wait_dialog("History");
    page.wait_present("history-session-1");
    press(page.cx, "end");
    press(page.cx, "right");
    press(page.cx, "down");
    press(page.cx, "enter");
    page.wait_present("entry-change-0");
    let change = page.cx.debug_bounds("entry-change-0").expect("drawn");
    assert!(change.left() >= px(0.0) && change.right() <= screen.width);

    press(page.cx, "escape");
    assert_eq!(page.dialog().as_deref(), Some("History"));
    press(page.cx, "escape");
    assert_eq!(page.dialog(), None);
    // Focus is back on what opened History.
    press(page.cx, "enter");
    page.wait_dialog("History");
    page.close();
}

#[gpui::test]
fn the_arrow_keys_page_through_a_line_taller_than_the_screen(cx: &mut TestAppContext) {
    let long = "Lord, have mercy on us all. ".repeat(300);
    let entries = [("Litany", content(None, &long))];
    let mut page = open(cx, "history-tall", &entries, &[]);
    page.cx.simulate_resize(size(px(1366.0), px(768.0)));
    let id = page.id_of("Litany");
    let head = page.history_of(id).last().expect("a head").id;
    let session = HistorySessionId::from_entity(entity(99));
    let shorter = content(None, "Amen.");
    let saved = page
        .slot
        .with(|storage| storage.save_response_entry(id, shorter, session, head));
    page.cx
        .foreground_executor()
        .block_test(saved.expect("open"))
        .expect("saved");

    page.show_history(id);
    page.compare_creation();
    // When the current one was saved, then the long response.
    press(page.cx, "down");
    let entered = page.cx.debug_bounds("entry-change-1").expect("drawn");
    assert!(entered.size.height > px(768.0), "{entered:?}");
    press(page.cx, "down");
    let paged = page.cx.debug_bounds("entry-change-1").expect("drawn");
    assert!(paged.top() < entered.top(), "{paged:?} after {entered:?}");
    press(page.cx, "up");
    let back = page.cx.debug_bounds("entry-change-1").expect("drawn");
    assert!(back.top() > paged.top(), "{back:?} after {paged:?}");
    page.close();
}
