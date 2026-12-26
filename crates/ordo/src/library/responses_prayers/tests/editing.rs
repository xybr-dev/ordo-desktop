//! The editor of one Response or prayer, through the shell and a real parish
//! store.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use domain::{
    identity::{ExchangeId, HistorySessionId, ResponseEntryId, RevisionId},
    projected_header::HeaderChoice,
    reusable_content::{
        LiturgicalRole, PromptSpeaker, ReferenceKind, ResponseContent, ResponseSpeaker,
    },
    song_library::languages,
};
use gpui::{ClipboardItem, Entity, TestAppContext, px, size};
use presentation::state::LiveState;
use storage::{ResponseEntryContent, StorageError};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{Page, content, interrupted_session, open, press, settle};
use crate::{
    edit_session::SaveState,
    library::{
        browser::{Listing, Revisions, Source},
        responses_prayers::{ResponseEditor, Responses, editor::Slot},
        saving::{Head, Saving},
    },
    shell::{rail::Destination, tests::recovery_startup::use_projector},
    songs::{
        StorageSlot,
        choirs::tests::{click, present, wait},
        lyrics::tests::{entity, toasts},
    },
    themes::runtime::StoreFuture,
};

/// The one exchange `content` builds.
pub(super) fn first() -> ExchangeId {
    ExchangeId::from_entity(entity(1))
}

pub(super) fn two_entries() -> [(&'static str, ResponseContent); 2] {
    [
        ("Amen", content(None, "Amen.")),
        ("Greeting", content(None, "And with your spirit.")),
    ]
}

impl Page<'_> {
    pub(super) fn editor(&mut self) -> Entity<ResponseEditor> {
        let browser = self.browser();
        wait(self.cx, |cx| {
            settle(cx);
            browser.read_with(cx, |browser, _| browser.editor().is_some())
        });
        settle(self.cx);
        browser.read_with(self.cx, |browser, _| browser.editor().expect("open"))
    }

    pub(super) fn saving(&mut self) -> Saving<ResponseContent> {
        self.editor();
        let browser = self.browser();
        browser.read_with(self.cx, |browser, _| browser.saving().expect("open"))
    }

    /// Puts the keyboard in `slot` and selects what is there.
    pub(super) fn focus_text(&mut self, slot: Slot) {
        let editor = self.editor();
        let input = editor.read_with(self.cx, |editor, _| editor.input_of(slot).expect("drawn"));
        self.cx.update(|window, cx| input.focus(window, cx));
        settle(self.cx);
        self.cx.simulate_keystrokes("ctrl-a");
    }

    pub(super) fn replace(&mut self, slot: Slot, text: &str) {
        self.focus_text(slot);
        self.cx.simulate_input(text);
        settle(self.cx);
    }

    pub(super) fn text(&mut self, slot: Slot) -> String {
        let editor = self.editor();
        let input = editor.read_with(self.cx, |editor, _| editor.input_of(slot).expect("drawn"));
        self.cx.update(|_, cx| input.value(cx).to_string())
    }

    pub(super) fn stored_contents(&mut self) -> Vec<ResponseEntryContent> {
        self.stored()
            .entries
            .iter()
            .map(|record| ResponseEntryContent {
                name: record.entry.name().to_owned(),
                content: record.entry.content().clone(),
            })
            .collect()
    }

    /// Waits for the save's own reply, before which Undo is refused.
    pub(super) fn wait_saved(&mut self) {
        let saving = self.saving();
        wait(self.cx, |cx| {
            settle(cx);
            cx.update(|_, cx| saving.state(cx)) == SaveState::Saved
        });
    }

    /// Waits for the store to hold what `done` asks for.
    #[track_caller]
    pub(super) fn wait_stored(&mut self, done: impl Fn(&[ResponseEntryContent]) -> bool) {
        for _ in 0..400 {
            settle(self.cx);
            if done(&self.stored_contents()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the store never held it: {:#?}", self.stored_contents());
    }

    pub(super) fn wait_present(&mut self, selector: &'static str) {
        wait(self.cx, |cx| {
            settle(cx);
            present(cx, selector)
        });
    }

    pub(super) fn use_source(&mut self, source: Rc<dyn Source<Responses>>) {
        let shell = self.shell.clone();
        self.cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.set_prayers_source(source, window, cx));
        });
        settle(self.cx);
    }
}

pub(super) fn response(entry: &ResponseEntryContent) -> &str {
    &entry.content.exchanges[0].response.text
}

pub(super) fn named<'a>(
    stored: &'a [ResponseEntryContent],
    name: &str,
) -> Option<&'a ResponseEntryContent> {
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
    let editor = page.editor();
    let reason = editor.read_with(page.cx, |editor, _| editor.reason_of(Slot::Name));
    assert_eq!(reason, Some("An entry needs a name."));
    assert!(present(page.cx, "reusable-entry-name-reason"));
    assert!(named(&page.stored_contents(), "Amen").is_some());
    page.close();
}

#[gpui::test]
fn undo_takes_back_a_typing_session_and_the_text_shows_it(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-undo", &two_entries(), &[]);
    page.click("row-Amen");
    page.replace(Slot::Response(first()), "So be it.");
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "So be it."));

    page.wait_saved();
    let saving = page.saving();
    page.cx.update(|_, cx| saving.step(true, cx));
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "Amen."));

    assert_eq!(page.text(Slot::Response(first())), "Amen.");
    page.close();
}

#[gpui::test]
fn the_keyboard_goes_with_an_exchange_moved_by_button_to_either_end(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-move-keys", &two_entries(), &[]);
    page.cx.simulate_resize(size(px(1600.0), px(2000.0)));
    page.click("row-Amen");
    page.editor();
    page.click("button-Add exchange");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|entry| entry.content.exchanges.len() == 2)
    });
    let added_first = |page: &mut Page<'_>, first_one: bool| {
        page.wait_stored(move |stored| {
            named(stored, "Amen")
                .is_some_and(|entry| (entry.content.exchanges[1].id == first()) == first_one)
        });
    };

    // The added exchange goes up, and **Move down** on it takes the keyboard;
    // at the bottom again **Move up** does.
    page.click("button-Move up");
    added_first(&mut page, true);
    press(page.cx, "enter");
    added_first(&mut page, false);
    press(page.cx, "enter");
    added_first(&mut page, true);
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

/// The real store, with writes that can be held back or made to fail.
pub(super) struct Scripted {
    slot: StorageSlot,
    /// While set, a write is not answered until its sender is dropped.
    held: RefCell<Option<async_channel::Receiver<()>>>,
    /// How many of the next content saves fail.
    failing_saves: Cell<usize>,
}

impl Scripted {
    pub(super) fn over(page: &Page<'_>, failing_saves: usize) -> Rc<Self> {
        Rc::new(Self {
            slot: page.slot.clone(),
            held: RefCell::new(None),
            failing_saves: Cell::new(failing_saves),
        })
    }

    pub(super) fn hold(&self) -> async_channel::Sender<()> {
        let (open, shut) = async_channel::bounded(1);
        *self.held.borrow_mut() = Some(shut);
        open
    }

    fn answer<T: 'static>(&self, answer: StoreFuture<T>) -> StoreFuture<T> {
        let held = self.held.borrow().clone();
        Box::pin(async move {
            if let Some(held) = held {
                let _ = held.recv().await;
            }
            answer.await
        })
    }
}

impl Source<Responses> for Scripted {
    fn list(&self) -> StoreFuture<Listing<Responses>> {
        Source::<Responses>::list(&self.slot)
    }

    fn create(&self, name: String, content: ResponseContent) -> StoreFuture<ResponseEntryId> {
        Source::<Responses>::create(&self.slot, name, content)
    }

    fn rename(
        &self,
        id: ResponseEntryId,
        name: String,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        let renamed = Source::<Responses>::rename(&self.slot, id, name, session, expected);
        self.answer(renamed)
    }

    fn save(
        &self,
        id: ResponseEntryId,
        content: ResponseContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        let left = self.failing_saves.get();
        if left > 0 {
            self.failing_saves.set(left - 1);
            return self.answer(Box::pin(async { Err(StorageError::Busy) }));
        }
        let saved = Source::<Responses>::save(&self.slot, id, content, session, expected);
        self.answer(saved)
    }

    fn history(&self, id: ResponseEntryId) -> StoreFuture<Revisions<ResponseContent>> {
        Source::<Responses>::history(&self.slot, id)
    }

    fn restore(
        &self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        let restored = Source::<Responses>::restore(&self.slot, revision, expected);
        self.answer(restored)
    }

    fn archive(&self, id: ResponseEntryId) -> StoreFuture<()> {
        Source::<Responses>::archive(&self.slot, id)
    }

    fn unarchive(&self, id: ResponseEntryId) -> StoreFuture<()> {
        Source::<Responses>::unarchive(&self.slot, id)
    }

    fn delete(&self, id: ResponseEntryId) -> StoreFuture<()> {
        Source::<Responses>::delete(&self.slot, id)
    }

    fn references(&self, id: ResponseEntryId) -> StoreFuture<Vec<ReferenceKind>> {
        Source::<Responses>::references(&self.slot, id)
    }
}

#[gpui::test]
fn a_failed_save_asks_before_another_row_or_destination(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-failed", &two_entries(), &[]);
    let source = Scripted::over(&page, usize::MAX);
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

pub(super) fn end_presentation(page: &mut Page<'_>) {
    page.click("header-exit-presenter");
    if present(page.cx, "button-End presentation") {
        page.click("button-End presentation");
    }
}

#[gpui::test]
fn a_save_that_fails_late_opens_nothing_over_the_presenter(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-late", &two_entries(), &[]);
    use_projector(&page.shell, page.cx);
    let source = Scripted::over(&page, usize::MAX);
    page.use_source(source.clone());
    page.click("row-Amen");
    let held = source.hold();
    page.replace(Slot::Response(first()), "Mine.");
    page.click("row-Greeting");
    page.click("button-Present");
    page.click("primary-action");

    drop(held);
    settle(page.cx);
    assert_eq!(page.dialog(), None);
    page.cx.simulate_keystrokes("space");
    settle(page.cx);
    let shell = page.shell.clone();
    let live = shell.read_with(page.cx, |shell, cx| {
        let presenter = shell.presenter().expect("the Presenter is open");
        presenter.read(cx).engine().state().live()
    });
    assert_eq!(live, LiveState::Live);

    end_presentation(&mut page);
    assert_eq!(page.text(Slot::Response(first())), "Mine.");
    page.close();
}

#[gpui::test]
fn a_recovered_session_does_not_wait_on_edited_words(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-recovery", &two_entries(), &[]);
    use_projector(&page.shell, page.cx);
    page.click("row-Amen");
    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("Mine.");

    let shell = page.shell.clone();
    shell.update_in(page.cx, |shell, window, cx| {
        shell.finish_startup_recovery(interrupted_session(), window, cx);
    });
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "Mine."));
    assert!(shell.read_with(page.cx, |shell, _| shell.presenter_mode().is_presenter()));
    assert_eq!(page.dialog(), None);
    end_presentation(&mut page);
    page.close();
}

#[gpui::test]
fn a_retyped_prompt_keeps_who_says_it(cx: &mut TestAppContext) {
    let mut asked = content(Some("Let us pray."), "Amen.");
    if let Some(prompt) = &mut asked.exchanges[0].prompt {
        prompt.speaker = PromptSpeaker::Deacon;
    }
    let mut page = open(cx, "editor-speaker", &[("Amen", asked)], &[]);
    page.click("row-Amen");

    page.focus_text(Slot::Prompt(first()));
    page.cx.simulate_keystrokes("backspace");
    page.wait_stored(|stored| stored[0].content.exchanges[0].prompt.is_none());
    page.cx.simulate_input("Pray.");
    page.wait_stored(|stored| {
        stored[0].content.exchanges[0]
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.speaker == PromptSpeaker::Deacon)
    });
    page.close();
}

#[gpui::test]
fn every_role_and_the_language_are_stored(cx: &mut TestAppContext) {
    let entries = [("Amen", content(Some("Let us pray."), "Amen."))];
    let mut page = open(cx, "editor-roles", &entries, &[]);
    page.cx.simulate_resize(size(px(1600.0), px(2000.0)));
    page.click("row-Amen");
    page.editor();

    page.click("button-Liturgical role: Greeting");
    // The last roles are below the popup's fold.
    page.click("choice-1");
    page.wait_stored(|stored| stored[0].content.role == LiturgicalRole::PenitentialAct);
    page.click("button-Language: English");
    page.click("choice-0");
    let language = languages()[0].name();
    page.wait_stored(|stored| stored[0].content.language == language);
    page.click("button-Prompt 1 role: Priest");
    page.click("choice-1");
    page.wait_stored(|stored| {
        stored[0].content.exchanges[0]
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.speaker == PromptSpeaker::Deacon)
    });
    page.click("button-Response 1 role: All");
    page.click("choice-1");
    page.wait_stored(|stored| {
        stored[0].content.exchanges[0].response.speaker == ResponseSpeaker::Choir
    });
    page.close();
}

#[gpui::test]
fn ctrl_z_and_ctrl_y_take_back_and_redo_a_move(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-keys", &two_entries(), &[]);
    page.cx.simulate_resize(size(px(1600.0), px(2000.0)));
    page.click("row-Amen");
    page.editor();
    page.click("button-Add exchange");
    page.wait_stored(|stored| stored.iter().any(|e| e.content.exchanges.len() == 2));
    let moved = |stored: &[ResponseEntryContent]| {
        named(stored, "Amen").is_some_and(|e| e.content.exchanges[1].id == first())
    };
    // The last card's button: it reaches the top and goes dim.
    page.click("button-Move up");
    page.wait_stored(moved);
    page.wait_saved();

    press(page.cx, "ctrl-z");
    page.wait_stored(|stored| !moved(stored));
    page.wait_saved();
    press(page.cx, "ctrl-y");
    page.wait_stored(moved);
    page.wait_saved();

    page.click("button-Remove");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|e| e.content.exchanges.len() == 1)
    });
    page.wait_saved();
    press(page.cx, "ctrl-z");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|e| e.content.exchanges.len() == 2)
    });
    page.close();
}

#[gpui::test]
fn the_header_choice_shows_what_undo_left_stored(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-header-undo", &two_entries(), &[]);
    page.click("row-Amen");
    page.editor();
    page.click("button-Response header: Mass plan default");
    page.click("choice-1");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|e| e.content.header == HeaderChoice::Hide)
    });
    page.click("button-Response header: Hidden");
    page.click("choice-2");
    assert!(present(page.cx, "reusable-header-text-reason"));

    page.wait_saved();
    let saving = page.saving();
    page.cx.update(|_, cx| saving.step(true, cx));
    page.wait_present("reusable-header-unsaid");
    assert!(!present(page.cx, "reusable-header-text-reason"));
    page.close();
}

#[gpui::test]
fn a_header_brought_back_by_undo_is_shown(cx: &mut TestAppContext) {
    let mut own = content(None, "Amen.");
    own.header = HeaderChoice::Own("TUBAG:".to_owned());
    let mut page = open(cx, "editor-header-back", &[("Amen", own)], &[]);
    page.click("row-Amen");
    page.focus_text(Slot::Header);
    page.cx.simulate_keystrokes("backspace");
    settle(page.cx);
    page.click("button-Response header: Own text");
    page.click("choice-0");
    page.wait_stored(|stored| stored[0].content.header == HeaderChoice::Inherit);

    page.wait_saved();
    let saving = page.saving();
    page.cx.update(|_, cx| saving.step(true, cx));
    page.wait_stored(|stored| stored[0].content.header != HeaderChoice::Inherit);
    assert_eq!(page.text(Slot::Header), "TUBAG:");
    page.close();
}

#[gpui::test]
fn leaving_the_entry_takes_its_undo_toast_with_it(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-toast", &two_entries(), &[]);
    page.click("row-Amen");
    page.editor();
    page.click("button-Add exchange");
    page.wait_toast("Added exchange 2.");

    page.click("row-Greeting");
    page.wait_stored(|stored| {
        named(stored, "Amen").is_some_and(|e| e.content.exchanges.len() == 2)
    });
    page.editor();
    let shell = page.shell.clone();
    wait(page.cx, |cx| {
        settle(cx);
        !toasts(&shell, cx)
            .iter()
            .any(|toast| toast == "Added exchange 2.")
    });
    page.close();
}

#[gpui::test]
fn words_typed_while_a_save_runs_are_saved_after_it(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-in-flight", &two_entries(), &[]);
    let source = Scripted::over(&page, 0);
    page.use_source(source.clone());
    page.click("row-Amen");
    let held = source.hold();
    page.replace(Slot::Response(first()), "One.");
    // Past the pause that sends the save.
    settle(page.cx);
    settle(page.cx);
    page.cx.simulate_input(" Two.");

    drop(held);
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "One. Two."));
    assert_eq!(page.text(Slot::Response(first())), "One. Two.");
    page.close();
}

#[gpui::test]
fn retry_saves_the_words_and_goes_on(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-retry", &two_entries(), &[]);
    let source = Scripted::over(&page, 1);
    page.use_source(source);
    page.click("row-Amen");
    page.replace(Slot::Response(first()), "Mine.");

    page.click("row-Greeting");
    page.wait_dialog("Couldn\u{2019}t save");
    page.click("button-Retry save");
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "Mine."));
    let greeting = page.id_of("Greeting");
    settle(page.cx);
    assert_eq!(page.selected(), Some(greeting));
    page.close();
}

#[gpui::test]
fn a_name_typed_back_after_half_a_save_is_stored_again(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-half", &two_entries(), &[]);
    let source = Scripted::over(&page, 1);
    page.use_source(source);
    page.click("row-Amen");
    let saving = page.saving();
    page.cx.update(|_, cx| {
        saving.typed(
            |entry| {
                entry.name = "Other".to_owned();
                entry.content.exchanges[0].response.text = "Mine.".to_owned();
            },
            cx,
        );
        saving.flush(cx);
    });
    page.wait_present("button-Retry save");
    assert!(named(&page.stored_contents(), "Other").is_some());

    page.cx.update(|_, cx| {
        saving.typed(
            |entry| {
                entry.name = "Amen".to_owned();
                entry.content.exchanges[0].response.text = "Amen.".to_owned();
            },
            cx,
        );
        saving.retry(cx);
    });
    page.wait_stored(|stored| named(stored, "Amen").is_some_and(|e| response(e) == "Amen."));
    page.close();
}

#[gpui::test]
fn quit_with_a_save_that_fails_asks_and_stays(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-quit-failed", &two_entries(), &[]);
    let source = Scripted::over(&page, usize::MAX);
    page.use_source(source);
    page.click("row-Amen");
    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("Mine.");
    let shell = page.shell.clone();
    shell.update_in(page.cx, |shell, window, cx| shell.allow_close(window, cx));
    settle(page.cx);

    page.click("button-Quit");
    page.wait_dialog("Couldn\u{2019}t save");
    assert!(!shell.read_with(page.cx, |shell, _| shell.quit_confirmed()));
    page.click("button-Keep editing");
    assert_eq!(page.text(Slot::Response(first())), "Mine.");
    page.close();
}

#[gpui::test]
fn leaving_during_a_conflict_offers_no_retry(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-leave-conflict", &two_entries(), &[]);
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

    page.click("row-Greeting");
    page.wait_dialog("Couldn\u{2019}t save");
    assert!(!present(page.cx, "button-Retry save"));
    let said = page.cx.update(|_, cx| saving.held_back(cx));
    assert!(said.is_some_and(|words| words.contains("changed elsewhere")));
    page.click("button-Leave without saving");
    let greeting = page.id_of("Greeting");
    assert_eq!(page.selected(), Some(greeting));
    page.close();
}

#[gpui::test]
fn archive_writes_the_typed_words_first_and_so_does_its_undo(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-archive", &two_entries(), &[]);
    page.click("row-Amen");
    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("Mine.");

    page.choose("Amen", 1);
    page.wait_toast("Archived Amen. Mass plans that use it keep it.");
    let stored = page.stored_contents();
    assert_eq!(named(&stored, "Amen").map(response), Some("Mine."));

    page.focus_text(Slot::Response(first()));
    page.cx.simulate_input("Also mine.");
    page.click("button-Undo");
    page.wait_toast("Restored Amen.");
    let stored = page.stored_contents();
    assert_eq!(named(&stored, "Greeting").map(response), Some("Also mine."));
    page.close();
}

#[gpui::test]
fn the_slides_follow_an_edit(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-slides-edit", &two_entries(), &[]);
    page.click("row-Amen");
    page.replace(Slot::Response(first()), "One.");
    page.cx.simulate_keystrokes("enter enter");
    page.cx.simulate_input("Two.");
    page.wait_present("reusable-slide-1-2");
    page.close();
}

#[gpui::test]
fn pasted_lines_in_a_name_keep_a_space_between_words(cx: &mut TestAppContext) {
    let mut page = open(cx, "editor-paste", &two_entries(), &[]);
    page.click("row-Amen");
    page.focus_text(Slot::Name);
    page.cx
        .write_to_clipboard(ClipboardItem::new_string("Holy\r\nHoly".to_owned()));
    press(page.cx, "ctrl-v");
    page.wait_stored(|stored| named(stored, "Holy Holy").is_some());
    page.close();
}
