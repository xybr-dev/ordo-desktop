//! The editor of one Response or prayer, through the shell and a real parish
//! store.

use std::{rc::Rc, time::Duration};

use domain::{
    identity::{ExchangeId, HistorySessionId, ResponseEntryId, RevisionId},
    projected_header::HeaderChoice,
    reusable_content::{ReferenceKind, ResponseContent},
};
use gpui::{Entity, TestAppContext, px, size};
use storage::{ResponseEntryContent, StorageError};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{Page, content, open, press, settle};
use crate::{
    library::{
        browser::{Listing, Source},
        responses_prayers::{ResponseEditor, Responses, editor::Slot},
        saving::{Head, Saving},
    },
    shell::{rail::Destination, tests::recovery_startup::use_projector},
    songs::{
        StorageSlot,
        choirs::tests::{click, present, wait},
        lyrics::tests::entity,
    },
    themes::runtime::StoreFuture,
};

/// The one exchange `content` builds.
fn first() -> ExchangeId {
    ExchangeId::from_entity(entity(1))
}

fn two_entries() -> [(&'static str, ResponseContent); 2] {
    [
        ("Amen", content(None, "Amen.")),
        ("Greeting", content(None, "And with your spirit.")),
    ]
}

impl Page<'_> {
    fn editor(&mut self) -> Entity<ResponseEditor> {
        let browser = self.browser();
        wait(self.cx, |cx| {
            settle(cx);
            browser.read_with(cx, |browser, _| browser.editor().is_some())
        });
        settle(self.cx);
        browser.read_with(self.cx, |browser, _| browser.editor().expect("open"))
    }

    fn saving(&mut self) -> Saving<ResponseContent> {
        self.editor();
        let browser = self.browser();
        browser.read_with(self.cx, |browser, _| browser.saving().expect("open"))
    }

    /// Puts the keyboard in `slot` and selects what is there.
    fn focus_text(&mut self, slot: Slot) {
        let editor = self.editor();
        let input = editor.read_with(self.cx, |editor, _| editor.input_of(slot).expect("drawn"));
        self.cx.update(|window, cx| input.focus(window, cx));
        settle(self.cx);
        self.cx.simulate_keystrokes("ctrl-a");
    }

    fn replace(&mut self, slot: Slot, text: &str) {
        self.focus_text(slot);
        self.cx.simulate_input(text);
        settle(self.cx);
    }

    fn text(&mut self, slot: Slot) -> String {
        let editor = self.editor();
        let input = editor.read_with(self.cx, |editor, _| editor.input_of(slot).expect("drawn"));
        self.cx.update(|_, cx| input.value(cx).to_string())
    }

    fn stored_contents(&mut self) -> Vec<ResponseEntryContent> {
        self.stored()
            .entries
            .iter()
            .map(|record| ResponseEntryContent {
                name: record.entry.name().to_owned(),
                content: record.entry.content().clone(),
            })
            .collect()
    }

    /// Waits for the store to hold what `done` asks for.
    fn wait_stored(&mut self, done: impl Fn(&[ResponseEntryContent]) -> bool) {
        for _ in 0..400 {
            settle(self.cx);
            if done(&self.stored_contents()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the store never held it");
    }

    fn wait_present(&mut self, selector: &'static str) {
        wait(self.cx, |cx| {
            settle(cx);
            present(cx, selector)
        });
    }

    fn use_source(&mut self, source: Rc<dyn Source<Responses>>) {
        let shell = self.shell.clone();
        self.cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.set_prayers_source(source, window, cx));
        });
        settle(self.cx);
    }
}

fn response(entry: &ResponseEntryContent) -> &str {
    &entry.content.exchanges[0].response.text
}

fn named<'a>(stored: &'a [ResponseEntryContent], name: &str) -> Option<&'a ResponseEntryContent> {
    stored.iter().find(|entry| entry.name == name)
}

#[gpui::test]
fn typed_words_are_stored_exactly_and_a_name_in_use_is_accepted(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-words", &two_entries(), &[]);
    page.click("row-Amen");

    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("  amen,");
    page.cx.simulate_keystrokes("enter");
    page.cx.simulate_input("Amen. ");
    let words = "  amen,\nAmen. ";
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|entry| response(entry) == words));

    page.replace(Slot::Prompt(first()), "Let us pray.");
    page.replace(Slot::Name, "Greeting");
    page.wait_stored(|stored| {
        stored
            .iter()
            .filter(|entry| entry.name == "Greeting")
            .count()
            == 2
            && stored.iter().any(|entry| {
                response(entry) == words
                    && entry.content.exchanges[0]
                        .prompt
                        .as_ref()
                        .is_some_and(|prompt| prompt.text.for_operator() == "Let us pray.")
            })
    });
    assert_eq!(page.text(Slot::Response(first())), words);
    page.close();
}

#[gpui::test]
fn a_blank_name_is_refused_in_words_and_stays_typed(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-blank", &two_entries(), &[]);
    page.click("row-Amen");

    page.replace(Slot::Name, "   ");
    page.focus_text(Slot::Response(first()));
    settle(page.cx);

    assert_eq!(page.text(Slot::Name), "   ");
    assert!(named(&page.stored_contents(), "Amen").is_some());
    page.close();
}

#[gpui::test]
fn undo_takes_back_a_typing_session_and_the_text_shows_it(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-undo", &two_entries(), &[]);
    page.click("row-Amen");
    page.replace(Slot::Response(first()), "So be it.");
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "So be it."));

    let saving = page.saving();
    page.cx.update(|_, cx| saving.step(true, cx));
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "Amen."));

    assert_eq!(page.text(Slot::Response(first())), "Amen.");
    page.close();
}

#[gpui::test]
fn an_exchange_is_added_removed_and_brought_back(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-exchanges", &two_entries(), &[]);
    // Tall enough that both cards are on the window, where a click lands.
    page.cx.simulate_resize(size(px(1600.0), px(2000.0)));
    page.click("row-Amen");
    page.editor();

    page.click("button-Add exchange");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|entry| entry.content.exchanges.len() == 2)
    });
    // Buttons are found by their label: the last card's is the one found.
    page.click("button-Move up");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|entry| entry.content.exchanges[1].id == first())
    });
    page.click("button-Remove");
    page.wait_toast("Removed exchange 2.");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|entry| entry.content.exchanges.len() == 1)
    });
    page.click("button-Undo");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|entry| entry.content.exchanges.len() == 2)
    });
    page.close();
}

#[gpui::test]
fn text_typed_just_before_another_row_is_saved(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-leave", &two_entries(), &[]);
    page.click("row-Amen");
    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("Amen, amen.");

    page.click("row-Greeting");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|entry| response(entry) == "Amen, amen.")
    });
    let greeting = page.id_of("Greeting");
    assert_eq!(page.selected(), Some(greeting));
    page.close();
}

#[gpui::test]
fn a_newer_revision_is_not_overwritten_and_the_words_stay(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-conflict", &two_entries(), &[]);
    page.click("row-Amen");
    let saving = page.saving();
    let id = page.id_of("Amen");
    let renamed = page.slot.with(|storage| {
        storage.rename_response_entry(
            id,
            "Elsewhere".to_owned(),
            HistorySessionId::from_entity(entity(7)),
            saving.head().revision,
        )
    });
    page.cx
        .foreground_executor()
        .block_test(renamed.expect("open"))
        .expect("renamed");

    page.replace(Slot::Response(first()), "Mine.");
    wait(page.cx, |cx| {
        settle(cx);
        saving.conflicted()
    });
    assert_eq!(page.text(Slot::Response(first())), "Mine.");
    let stored = page.stored_contents();
    assert_eq!(named(&stored, "Elsewhere").map(response), Some("Amen."));

    page.click("button-Discard my changes and reload");
    wait(page.cx, |cx| {
        settle(cx);
        !saving.conflicted() || present(cx, "reusable-save-state")
    });
    page.wait_stored(|stored| named(stored, "Elsewhere").is_some());
    let _ = page.editor();
    assert_eq!(page.text(Slot::Name), "Elsewhere");
    assert_eq!(page.text(Slot::Response(first())), "Amen.");
    page.close();
}

/// A store whose saves fail, everything else real.
struct Failing(StorageSlot);

impl Source<Responses> for Failing {
    fn list(&self) -> StoreFuture<Listing<Responses>> {
        Source::<Responses>::list(&self.0)
    }

    fn create(&self, name: String, content: ResponseContent) -> StoreFuture<ResponseEntryId> {
        Source::<Responses>::create(&self.0, name, content)
    }

    fn rename(
        &self,
        _: ResponseEntryId,
        _: String,
        _: HistorySessionId,
        _: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        Box::pin(async { Err(StorageError::Busy) })
    }

    fn save(
        &self,
        _: ResponseEntryId,
        _: ResponseContent,
        _: HistorySessionId,
        _: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        Box::pin(async { Err(StorageError::Busy) })
    }

    fn archive(&self, id: ResponseEntryId) -> StoreFuture<()> {
        Source::<Responses>::archive(&self.0, id)
    }

    fn unarchive(&self, id: ResponseEntryId) -> StoreFuture<()> {
        Source::<Responses>::unarchive(&self.0, id)
    }

    fn delete(&self, id: ResponseEntryId) -> StoreFuture<()> {
        Source::<Responses>::delete(&self.0, id)
    }

    fn references(&self, id: ResponseEntryId) -> StoreFuture<Vec<ReferenceKind>> {
        Source::<Responses>::references(&self.0, id)
    }
}

#[gpui::test]
fn a_failed_save_asks_before_another_row_or_destination(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-failed", &two_entries(), &[]);
    let source = Rc::new(Failing(page.slot.clone()));
    page.use_source(source);
    page.click("row-Amen");
    let amen = page.id_of("Amen");
    page.replace(Slot::Response(first()), "Mine.");

    page.click("row-Greeting");
    page.wait_dialog("Couldn\u{2019}t save");
    page.click("button-Keep editing");
    assert_eq!(page.selected(), Some(amen));
    assert_eq!(page.text(Slot::Response(first())), "Mine.");

    page.click("button-Themes");
    page.wait_dialog("Couldn\u{2019}t save");
    page.click("button-Leave without saving");
    settle(page.cx);
    assert_eq!(page.destination(), Destination::Themes);
    let stored = page.stored_contents();
    assert_eq!(named(&stored, "Amen").map(response), Some("Amen."));
    page.close();
}

#[gpui::test]
fn quit_writes_what_is_typed_first(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-quit", &two_entries(), &[]);
    page.click("row-Amen");
    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("Mine.");
    let shell = page.shell.clone();
    let allowed = shell.update_in(page.cx, |shell, window, cx| shell.allow_close(window, cx));
    assert!(!allowed);
    settle(page.cx);

    // Nothing may settle after this, because the window closes.
    click(page.cx, "button-Quit");
    page.cx.run_until_parked();
    wait(page.cx, |cx| {
        shell.read_with(cx, |shell, _| shell.quit_confirmed())
    });
    let stored = page.stored_contents();
    assert_eq!(named(&stored, "Amen").map(response), Some("Mine."));
    page.close();
}

#[gpui::test]
fn present_writes_what_is_typed_without_asking(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-present", &two_entries(), &[]);
    use_projector(&page.shell, page.cx);
    page.click("row-Amen");
    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("Mine.");

    page.click("button-Present");
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "Mine."));
    assert_eq!(page.dialog(), None);
    page.click("header-exit-presenter");
    if present(page.cx, "button-End presentation") {
        page.click("button-End presentation");
    }
    page.close();
}

#[gpui::test]
fn each_paragraph_is_a_slide_and_one_that_cannot_fit_says_so(cx: &mut TestAppContext) {
    let word = "a".repeat(200);
    let entries = [(
        "Litany",
        content(None, &format!("Lord, hear us.\n\n{word}")),
    )];
    let mut page = open(cx, "editor-slides", &entries, &[]);
    page.click("row-Litany");
    page.editor();

    page.wait_present("reusable-trouble-1-2");
    assert!(present(page.cx, "reusable-slide-1-1"));
    assert!(!present(page.cx, "reusable-trouble-1-1"));
    // The header comes from the Mass plan, so these show none and say so.
    assert!(present(page.cx, "reusable-header-unsaid"));
    page.close();
}

#[gpui::test]
fn an_own_header_is_stored_once_it_has_words(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-header", &two_entries(), &[]);
    page.click("row-Amen");
    page.editor();

    page.click("button-Response header: Mass plan default");
    page.click("choice-2");
    settle(page.cx);
    let stored = page.stored_contents();
    assert_eq!(
        named(&stored, "Amen").map(|e| &e.content.header),
        Some(&HeaderChoice::Inherit)
    );
    page.replace(Slot::Header, "TUBAG:");
    page.wait_stored(|stored| {
        named(stored, "Amen")
            .is_some_and(|e| e.content.header == HeaderChoice::Own("TUBAG:".to_owned()))
    });
    assert!(!present(page.cx, "reusable-header-unsaid"));
    page.close();
}

#[gpui::test]
fn an_archived_entry_is_inspected_only(cx: &mut TestAppContext) {
    let entries = [("Amen", content(None, "Amen."))];
    let mut page = open(cx, "editor-archived", &entries, &["Amen"]);
    page.click("button-Show archived");
    page.click("row-Amen");
    page.editor();

    assert!(!present(page.cx, "button-Add exchange"));
    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("changed");
    settle(page.cx);
    assert_eq!(page.text(Slot::Response(first())), "Amen.");
    page.close();
}

#[gpui::test]
fn the_keyboard_alone_reaches_the_response_from_the_name(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-keyboard", &two_entries(), &[]);
    page.click("row-Amen");
    page.focus_text(Slot::Name);
    let editor = page.editor();
    let area = editor.read_with(page.cx, |editor, _| {
        editor.input_of(Slot::Response(first())).expect("drawn")
    });
    for _ in 0..30 {
        if page.cx.update(|window, cx| area.is_focused(window, cx)) {
            break;
        }
        press(page.cx, "tab");
    }
    assert!(page.cx.update(|window, cx| area.is_focused(window, cx)));
    page.close();
}

#[gpui::test]
fn the_editor_is_inside_the_pane_at_1366_by_768_and_200_percent(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-large", &two_entries(), &[]);
    page.click("row-Amen");
    page.cx.simulate_resize(size(px(1366.0), px(768.0)));
    let shell = page.shell.clone();
    shell.update(page.cx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    page.editor();

    let pane = page.cx.debug_bounds("reusable-detail").expect("pane");
    for selector in [
        "reusable-entry-name",
        "reusable-exchange-1",
        "reusable-slide-1-1",
    ] {
        page.wait_present(selector);
        let part = page.cx.debug_bounds(selector).expect("drawn");
        assert!(
            part.left() >= pane.left() && part.right() <= pane.right(),
            "{selector} is cut off"
        );
    }
    page.close();
}
