//! The History of a Response or prayer, through the shell and a real parish
//! store.

use std::rc::Rc;

use domain::identity::{HistorySessionId, ResponseEntryId};
use gpui::{TestAppContext, px, size};
use storage::ResponseEntryHistoryEntry;

use super::{
    Page, Unreadable, content,
    editing::{Scripted, end_presentation, first, named, response, two_entries},
    open, settle,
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
