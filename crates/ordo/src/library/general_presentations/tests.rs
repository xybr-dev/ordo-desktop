//! Behaviour of Library → General Presentations through the shell that hosts
//! it, over a real parish store.

use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

use domain::{
    identity::{GeneralPresentationId, HistorySessionId, PresentationSlideId, RevisionId},
    reusable_content::{PresentationContent, PresentationSlide, ReferenceKind, SlideContent},
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use storage::{GeneralPresentationContent, GeneralPresentationList, StorageError};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{PresentationEditor, Presentations, PresentationsBrowser, editor::Slot};
use crate::{
    edit_session::SaveState,
    library::{
        browser::{Listing, Revisions, Source, State},
        saving::{Head, Saving},
    },
    shell::{ShellView, rail::Destination, tests::recovery_startup::use_projector},
    songs::{
        StorageSlot,
        choirs::tests::{click, open_parish, open_store, present, temp_dir, wait},
        lyrics::tests::{dialog, entity, toasts},
    },
    themes::runtime::StoreFuture,
};

struct Page<'a> {
    dir: PathBuf,
    slot: StorageSlot,
    shell: Entity<ShellView>,
    cx: &'a mut VisualTestContext,
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn press(cx: &mut VisualTestContext, key: &str) {
    let keystroke = gpui::Keystroke::parse(key).expect("key");
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
}

fn slide_id(n: u8) -> PresentationSlideId {
    PresentationSlideId::from_entity(entity(n))
}

fn words(n: u8, body: &str) -> PresentationSlide {
    PresentationSlide {
        id: slide_id(n),
        auto_play_seconds: None,
        content: SlideContent::Text {
            header: None,
            body: body.to_owned(),
            footer: None,
        },
    }
}

fn picture(n: u8) -> PresentationSlide {
    PresentationSlide {
        id: slide_id(n),
        auto_play_seconds: Some(12),
        content: SlideContent::Image {
            image: None,
            header: None,
            caption: Some("Fiesta".to_owned()),
            description: Some("The church".to_owned()),
        },
    }
}

fn content(slides: Vec<PresentationSlide>) -> PresentationContent {
    PresentationContent {
        slides,
        ..PresentationContent::default()
    }
}

fn two_entries() -> [(&'static str, PresentationContent); 2] {
    let mut thanks = content(vec![words(2, "Thank you.")]);
    thanks.purpose = Some("After Mass".to_owned());
    [
        ("Notices", content(vec![words(1, "Good morning.")])),
        ("Thanks", thanks),
    ]
}

/// The view over a fresh parish holding `entries`.
fn open<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
    entries: &[(&str, PresentationContent)],
) -> Page<'a> {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    let (slot, store) = open_parish(cx, &dir);
    for (name, content) in entries {
        let state = GeneralPresentationContent {
            name: (*name).to_owned(),
            content: content.clone(),
        };
        let created = slot.with(|storage| storage.create_general_presentation(state));
        cx.foreground_executor()
            .block_test(created.expect("open"))
            .expect("created");
    }
    let (shell, cx) = open_store(cx, store);
    click(cx, "tab-2");
    let mut page = Page {
        dir,
        slot,
        shell,
        cx,
    };
    page.wait_listed(entries.len());
    page
}

impl Page<'_> {
    fn browser(&mut self) -> Entity<PresentationsBrowser> {
        self.shell
            .read_with(self.cx, |shell, _| shell.presentations().clone())
    }

    fn wait_listed(&mut self, count: usize) {
        let browser = self.browser();
        wait(self.cx, |cx| {
            browser.read_with(cx, |browser, _| {
                *browser.state() == State::Ready && browser.listing().entries.len() == count
            })
        });
        settle(self.cx);
    }

    fn wait_toast(&mut self, text: &str) {
        let shell = self.shell.clone();
        wait(self.cx, |cx| {
            toasts(&shell, cx).iter().any(|toast| toast == text)
        });
        settle(self.cx);
    }

    fn wait_dialog(&mut self, title: &str) {
        let shell = self.shell.clone();
        wait(self.cx, |cx| dialog(&shell, cx).as_deref() == Some(title));
        settle(self.cx);
    }

    fn wait_present(&mut self, selector: &'static str) {
        wait(self.cx, |cx| {
            settle(cx);
            present(cx, selector)
        });
    }

    fn dialog(&mut self) -> Option<String> {
        dialog(&self.shell, self.cx)
    }

    fn click(&mut self, selector: &str) {
        click(self.cx, selector.to_owned().leak());
        settle(self.cx);
    }

    /// Lets every toast go, so that none covers a button.
    fn let_toasts_go(&mut self) {
        self.cx.executor().advance_clock(Duration::from_secs(7));
        settle(self.cx);
    }

    fn editor(&mut self) -> Entity<PresentationEditor> {
        let browser = self.browser();
        wait(self.cx, |cx| {
            settle(cx);
            browser.read_with(cx, |browser, _| browser.editor().is_some())
        });
        settle(self.cx);
        browser.read_with(self.cx, |browser, _| browser.editor().expect("open"))
    }

    fn saving(&mut self) -> Saving<PresentationContent> {
        self.editor();
        let browser = self.browser();
        browser.read_with(self.cx, |browser, _| browser.saving().expect("open"))
    }

    fn wait_saved(&mut self) {
        let saving = self.saving();
        wait(self.cx, |cx| {
            settle(cx);
            cx.update(|_, cx| saving.state(cx)) == SaveState::Saved
        });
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

    fn reason(&mut self, slot: Slot) -> Option<&'static str> {
        let editor = self.editor();
        editor.read_with(self.cx, |editor, _| editor.reason_of(slot))
    }

    fn stored(&mut self) -> GeneralPresentationList {
        let listed = self.slot.with(|storage| storage.general_presentations());
        self.cx
            .foreground_executor()
            .block_test(listed.expect("open"))
            .expect("listed")
    }

    fn stored_contents(&mut self) -> Vec<GeneralPresentationContent> {
        self.stored()
            .entries
            .iter()
            .map(|record| GeneralPresentationContent {
                name: record.entry.name().to_owned(),
                content: record.entry.content().clone(),
            })
            .collect()
    }

    fn stored_of(&mut self, name: &str) -> PresentationContent {
        let mut stored = self.stored_contents().into_iter();
        stored
            .find(|entry| entry.name == name)
            .map(|entry| entry.content)
            .expect("stored")
    }

    /// Waits for the store to hold what `done` asks for.
    #[track_caller]
    fn wait_stored(&mut self, done: impl Fn(&[GeneralPresentationContent]) -> bool) {
        for _ in 0..400 {
            settle(self.cx);
            if done(&self.stored_contents()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the store never held it: {:#?}", self.stored_contents());
    }

    /// Waits for `name`'s Slides to be stored as `bodies`, a picture as "".
    #[track_caller]
    fn wait_slides(&mut self, name: &str, bodies: &[&str]) {
        self.wait_stored(|stored| {
            stored
                .iter()
                .any(|entry| entry.name == name && bodies_of(&entry.content) == bodies)
        });
    }

    fn id_of(&mut self, name: &str) -> GeneralPresentationId {
        let browser = self.browser();
        browser.read_with(self.cx, |browser, _| {
            let mut listed = browser.listing().entries.iter();
            listed
                .find(|entry| entry.name == name)
                .map(|entry| entry.id)
                .expect("listed")
        })
    }

    fn names(&mut self) -> Vec<String> {
        let browser = self.browser();
        browser.read_with(self.cx, |browser, cx| {
            let shown = browser.visible(cx).into_iter();
            shown.map(|entry| entry.name.clone()).collect()
        })
    }

    fn selected(&mut self) -> Option<GeneralPresentationId> {
        let browser = self.browser();
        browser.read_with(self.cx, |browser, _| browser.selected())
    }

    /// Chooses row `at` of the menu of the selected entry `name`.
    fn choose(&mut self, name: &str, at: usize) {
        self.click(&format!("button-More actions for {name}"));
        self.click(&format!("choice-{at}"));
    }

    fn use_source(&mut self, source: Rc<dyn Source<Presentations>>) {
        let shell = self.shell.clone();
        self.cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.set_presentations_source(source, window, cx);
            });
        });
        settle(self.cx);
    }

    fn end_presentation(&mut self) {
        self.click("header-exit-presenter");
        if present(self.cx, "button-End presentation") {
            self.click("button-End presentation");
        }
    }

    fn close(self) {
        self.cx
            .foreground_executor()
            .block_test(self.slot.shutdown());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn bodies_of(content: &PresentationContent) -> Vec<&str> {
    let slides = content.slides.iter();
    slides
        .map(|slide| match &slide.content {
            SlideContent::Text { body, .. } => body.as_str(),
            SlideContent::Image { .. } => "",
        })
        .collect()
}

/// The real store, with content saves that can be made to fail.
struct Failing(StorageSlot, Cell<usize>);

impl Source<Presentations> for Failing {
    fn list(&self) -> StoreFuture<Listing<Presentations>> {
        Source::<Presentations>::list(&self.0)
    }

    fn create(
        &self,
        name: String,
        content: PresentationContent,
    ) -> StoreFuture<GeneralPresentationId> {
        Source::<Presentations>::create(&self.0, name, content)
    }

    fn rename(
        &self,
        id: GeneralPresentationId,
        name: String,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<PresentationContent>> {
        Source::<Presentations>::rename(&self.0, id, name, session, expected)
    }

    fn save(
        &self,
        id: GeneralPresentationId,
        content: PresentationContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<PresentationContent>> {
        let left = self.1.get();
        if left > 0 {
            self.1.set(left - 1);
            return Box::pin(async { Err(StorageError::Busy) });
        }
        Source::<Presentations>::save(&self.0, id, content, session, expected)
    }

    fn history(&self, id: GeneralPresentationId) -> StoreFuture<Revisions<PresentationContent>> {
        Source::<Presentations>::history(&self.0, id)
    }

    fn restore(
        &self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<PresentationContent>> {
        Source::<Presentations>::restore(&self.0, revision, expected)
    }

    fn archive(&self, id: GeneralPresentationId) -> StoreFuture<()> {
        Source::<Presentations>::archive(&self.0, id)
    }

    fn unarchive(&self, id: GeneralPresentationId) -> StoreFuture<()> {
        Source::<Presentations>::unarchive(&self.0, id)
    }

    fn delete(&self, id: GeneralPresentationId) -> StoreFuture<()> {
        Source::<Presentations>::delete(&self.0, id)
    }

    fn references(&self, id: GeneralPresentationId) -> StoreFuture<Vec<ReferenceKind>> {
        Source::<Presentations>::references(&self.0, id)
    }
}

#[gpui::test]
fn a_new_entry_starts_with_one_empty_text_slide_and_eight_seconds(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-new", &[]);
    assert!(present(page.cx, "reusable-empty"));

    page.click("reusable-new");
    page.cx.simulate_input("Notices");
    page.cx.simulate_keystrokes("enter");
    page.wait_toast("Created Notices.");

    let stored = page.stored_of("Notices");
    assert_eq!(stored.auto_play_seconds, 8);
    assert_eq!(bodies_of(&stored), [""]);
    assert_eq!(stored.slides[0].auto_play_seconds, None);
    page.close();
}

#[gpui::test]
fn search_covers_names_purposes_and_slide_words(cx: &mut TestAppContext) {
    let entries = [
        ("Notices", content(vec![picture(1)])),
        two_entries()[1].clone(),
    ];
    let mut page = open(cx, "presentations-search", &entries);
    let browser = page.browser();
    for (query, found) in [
        ("notic", "Notices"),
        ("after mass", "Thanks"),
        ("thank you", "Thanks"),
        ("fiesta", "Notices"),
        ("the church", "Notices"),
    ] {
        page.cx.update(|window, cx| {
            let field = browser.read(cx).search_field().clone();
            field.set_value("", window, cx);
            field.focus(window, cx);
        });
        page.cx.simulate_input(query);
        settle(page.cx);
        assert_eq!(page.names(), [found], "{query}");
    }
    page.close();
}

#[gpui::test]
fn an_entry_is_duplicated_archived_restored_and_deleted(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-lifecycle", &two_entries());
    page.click("row-Notices");
    page.editor();

    page.choose("Notices", 0);
    page.wait_dialog("Duplicate Notices");
    press(page.cx, "enter");
    page.wait_toast("Created Notices (copy).");
    let (original, copy) = (page.stored_of("Notices"), page.stored_of("Notices (copy)"));
    assert_eq!(bodies_of(&copy), bodies_of(&original));
    assert_ne!(copy.slides[0].id, original.slides[0].id);

    page.let_toasts_go();
    page.editor();
    page.choose("Notices (copy)", 1);
    page.wait_toast("Archived Notices (copy). Mass plans that use it keep it.");
    page.wait_listed(3);
    assert_eq!(page.names(), ["Notices", "Thanks"]);

    page.let_toasts_go();
    page.click("button-Show archived");
    page.click("row-Notices (copy)");
    page.editor();
    assert!(present(page.cx, "reusable-archived"));
    page.click("button-Restore");
    page.wait_toast("Restored Notices (copy).");

    page.let_toasts_go();
    page.editor();
    page.choose("Notices (copy)", 1);
    page.wait_toast("Archived Notices (copy). Mass plans that use it keep it.");
    page.let_toasts_go();
    page.editor();
    page.choose("Notices (copy)", 2);
    page.wait_dialog("Delete Notices (copy) permanently?");
    page.click("button-Delete permanently");
    page.wait_toast("Deleted Notices (copy) permanently.");
    assert_eq!(page.stored().entries.len(), 2);
    page.close();
}

#[gpui::test]
fn typed_words_and_times_are_stored_and_a_slide_says_which_applies(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-words", &two_entries());
    page.cx.simulate_resize(size(px(1600.0), px(2000.0)));
    page.click("row-Notices");
    let slide = slide_id(1);

    page.replace(Slot::Purpose, "Before Mass");
    page.replace(Slot::Header(slide), "Notice");
    page.replace(Slot::Body(slide), "  Silence your phones. ");
    page.replace(Slot::Footer(slide), "Parish office");
    page.replace(Slot::Time, "15");
    page.replace(Slot::SlideTime(slide), "20");
    page.wait_saved();

    let stored = page.stored_of("Notices");
    assert_eq!(stored.purpose.as_deref(), Some("Before Mass"));
    assert_eq!(stored.auto_play_seconds, 15);
    assert_eq!(stored.slides[0].auto_play_seconds, Some(20));
    assert_eq!(
        stored.slides[0].content,
        SlideContent::Text {
            header: Some("Notice".to_owned()),
            body: "  Silence your phones. ".to_owned(),
            footer: Some("Parish office".to_owned()),
        }
    );

    // Cleared, the Slide takes the entry's time again.
    page.focus_text(Slot::SlideTime(slide));
    press(page.cx, "backspace");
    page.wait_saved();
    assert_eq!(page.stored_of("Notices").slides[0].auto_play_seconds, None);
    assert!(present(page.cx, "reusable-applies-1"));
    page.close();
}

#[gpui::test]
fn a_time_that_is_not_whole_seconds_is_refused_in_words(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-time", &two_entries());
    page.click("row-Notices");

    for typed in ["0", "soon"] {
        page.replace(Slot::Time, typed);
        assert_eq!(
            page.reason(Slot::Time),
            Some("Type a whole number of seconds, 1 or more.")
        );
        assert_eq!(page.text(Slot::Time), typed);
    }
    page.replace(Slot::Name, " ");
    assert_eq!(page.reason(Slot::Name), Some("An entry needs a name."));
    page.focus_text(Slot::Purpose);
    page.wait_saved();
    assert_eq!(page.stored_of("Notices").auto_play_seconds, 8);
    page.close();
}

#[gpui::test]
fn a_slide_is_added_below_the_selected_one_moved_removed_and_brought_back(cx: &mut TestAppContext) {
    let entries = [("Notices", content(vec![words(1, "One"), words(2, "Two")]))];
    let mut page = open(cx, "presentations-slides", &entries);
    // Tall enough that every card is on the window, where a click lands.
    page.cx.simulate_resize(size(px(1600.0), px(3000.0)));
    page.click("row-Notices");

    page.replace(Slot::Body(slide_id(1)), "First");
    page.click("button-Add text Slide");
    page.wait_slides("Notices", &["First", "", "Two"]);
    page.cx.simulate_input("Between");
    page.wait_slides("Notices", &["First", "Between", "Two"]);

    // Buttons are found by their label: the last card's is the one found.
    page.let_toasts_go();
    page.click("button-Move up");
    page.wait_slides("Notices", &["First", "Two", "Between"]);
    page.let_toasts_go();
    page.click("button-Remove");
    page.wait_toast("Removed Slide 3.");
    page.wait_slides("Notices", &["First", "Two"]);
    page.click("button-Undo");
    page.wait_slides("Notices", &["First", "Two", "Between"]);
    page.close();
}

#[gpui::test]
fn a_stored_image_slide_is_said_in_words_timed_moved_and_removed(cx: &mut TestAppContext) {
    let entries = [("Notices", content(vec![words(1, "One"), picture(2)]))];
    let mut page = open(cx, "presentations-picture", &entries);
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    page.click("row-Notices");
    page.editor();
    assert!(present(page.cx, "reusable-no-picture-2"));
    assert!(!present(page.cx, "button-Add image Slide"));

    page.replace(Slot::SlideTime(slide_id(2)), "5");
    page.wait_stored(|stored| stored[0].content.slides[1].auto_play_seconds == Some(5));
    page.click("button-Move up");
    page.wait_slides("Notices", &["", "One"]);
    let moved = page.stored_of("Notices");
    assert_eq!(moved.slides[0].content, picture(2).content);
    page.close();
}

#[gpui::test]
fn text_that_does_not_fit_is_said_and_kept_whole(cx: &mut TestAppContext) {
    let word = "a".repeat(200);
    let body = format!("Welcome.\n\n{word}");
    let entries = [("Notices", content(vec![words(1, &body)]))];
    let mut page = open(cx, "presentations-fit", &entries);
    page.click("row-Notices");
    page.editor();

    page.wait_present("reusable-trouble-1-2");
    assert!(present(page.cx, "reusable-slide-1-1"));
    assert!(!present(page.cx, "reusable-trouble-1-1"));
    assert_eq!(page.text(Slot::Body(slide_id(1))), body);
    page.close();
}

#[gpui::test]
fn undo_takes_back_a_typing_session_and_the_text_shows_it(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-undo", &two_entries());
    page.click("row-Notices");
    page.replace(Slot::Body(slide_id(1)), "Good evening.");
    page.wait_slides("Notices", &["Good evening."]);

    page.wait_saved();
    let saving = page.saving();
    page.cx.update(|_, cx| saving.step(true, cx));
    page.wait_slides("Notices", &["Good morning."]);
    assert_eq!(page.text(Slot::Body(slide_id(1))), "Good morning.");
    page.close();
}

#[gpui::test]
fn a_newer_revision_is_not_overwritten_and_the_words_stay(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-conflict", &two_entries());
    page.click("row-Notices");
    page.editor();
    let id = page.id_of("Notices");
    page.rename_stored(id, "Elsewhere");

    page.replace(Slot::Body(slide_id(1)), "Mine.");
    page.wait_present("button-Discard my changes and reload");
    assert_eq!(bodies_of(&page.stored_of("Elsewhere")), ["Good morning."]);
    assert_eq!(page.text(Slot::Body(slide_id(1))), "Mine.");

    page.click("button-Discard my changes and reload");
    page.editor();
    assert_eq!(page.text(Slot::Name), "Elsewhere");
    page.close();
}

#[gpui::test]
fn a_failed_save_asks_before_another_row_or_destination(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-failed", &two_entries());
    let source = Failing(page.slot.clone(), Cell::new(usize::MAX));
    page.use_source(Rc::new(source));
    page.wait_listed(2);
    page.click("row-Notices");
    let notices = page.id_of("Notices");
    page.replace(Slot::Body(slide_id(1)), "Mine.");

    page.click("row-Thanks");
    page.wait_dialog("Couldn\u{2019}t save");
    page.click("button-Keep editing");
    assert_eq!(page.selected(), Some(notices));

    page.click("button-Themes");
    page.wait_dialog("Couldn\u{2019}t save");
    page.click("button-Leave without saving");
    settle(page.cx);
    let at = page
        .shell
        .read_with(page.cx, |shell, _| shell.destination());
    assert_eq!(at, Destination::Themes);
    assert_eq!(bodies_of(&page.stored_of("Notices")), ["Good morning."]);
    page.close();
}

#[gpui::test]
fn another_tab_writes_what_is_typed_and_asks_about_a_new_name(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-tab", &two_entries());
    page.click("row-Notices");
    page.focus_text(Slot::Body(slide_id(1)));
    page.cx.simulate_input("Mine.");
    page.click("tab-1");
    page.wait_slides("Notices", &["Mine."]);

    page.click("tab-2");
    page.click("reusable-new");
    page.cx.simulate_input("Appeal");
    page.click("tab-0");
    page.wait_dialog("Create Appeal?");
    page.click("button-Create entry");
    page.wait_toast("Created Appeal.");
    let shell = page.shell.clone();
    wait(page.cx, |cx| {
        shell.read_with(cx, |shell, cx| shell.local_view(cx) == Some("Songs"))
    });
    page.close();
}

#[gpui::test]
fn quit_writes_what_is_typed_first(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-quit", &two_entries());
    page.click("row-Notices");
    page.focus_text(Slot::Body(slide_id(1)));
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
    assert_eq!(bodies_of(&page.stored_of("Notices")), ["Mine."]);
    page.close();
}

#[gpui::test]
fn present_writes_what_is_typed_and_keeps_the_keyboard(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-present", &two_entries());
    use_projector(&page.shell, page.cx);
    page.click("row-Notices");
    page.focus_text(Slot::Body(slide_id(1)));
    page.cx.simulate_input("Mine.");

    page.click("button-Present");
    page.click("primary-action");
    page.wait_slides("Notices", &["Mine."]);
    assert_eq!(page.dialog(), None);
    press(page.cx, "space");
    let shell = page.shell.clone();
    let live = shell.read_with(page.cx, |shell, cx| {
        let presenter = shell.presenter().expect("the Presenter is open");
        presenter.read(cx).engine().state().live()
    });
    assert_eq!(live, presentation::state::LiveState::Live);
    page.end_presentation();
    page.close();
}

#[gpui::test]
fn history_shows_a_version_in_words_and_restores_it(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-history", &two_entries());
    page.cx.simulate_resize(size(px(1600.0), px(1400.0)));
    page.click("row-Notices");
    page.replace(Slot::Body(slide_id(1)), "Good evening.");
    page.wait_saved();
    page.let_toasts_go();

    page.click("reusable-history");
    page.wait_dialog("History");
    page.wait_present("history-session-1");
    page.click("history-session-1");
    page.click("history-revision-1-0");
    page.wait_present("entry-change-0");
    page.click("button-Restore this version");
    page.click("button-Restore entire entry");
    page.wait_slides("Notices", &["Good morning."]);
    page.close();
}

/// The task's end-to-end steps that can run before Mass plans link entries from
/// the screen.
#[gpui::test]
fn two_announcements_are_written_copied_retired_and_survive_a_restart(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-journey", &[]);
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    page.click("reusable-new");
    page.cx.simulate_input("Announcements");
    page.cx.simulate_keystrokes("enter");
    page.wait_toast("Created Announcements.");

    let first = page.stored_of("Announcements").slides[0].id;
    page.replace(Slot::Body(first), "Bible study on Thursday.");
    page.wait_saved();
    page.let_toasts_go();
    page.click("button-Add text Slide");
    page.cx.simulate_input("Choir practice on Friday.");
    let both = ["Bible study on Thursday.", "Choir practice on Friday."];
    page.wait_slides("Announcements", &both);

    page.wait_saved();
    page.let_toasts_go();
    page.choose("Announcements", 0);
    page.wait_dialog("Duplicate Announcements");
    press(page.cx, "enter");
    page.wait_toast("Created Announcements (copy).");
    page.let_toasts_go();
    page.editor();
    page.choose("Announcements (copy)", 1);
    page.wait_toast("Archived Announcements (copy). Mass plans that use it keep it.");
    page.click("button-Undo");
    page.wait_listed(2);

    let dir = page.dir.clone();
    let slot = page.slot.clone();
    page.cx.foreground_executor().block_test(slot.shutdown());
    let (slot, _store) = open_parish(page.cx, &dir);
    page.slot = slot;
    assert_eq!(bodies_of(&page.stored_of("Announcements")), both);
    assert_eq!(bodies_of(&page.stored_of("Announcements (copy)")), both);
    page.close();
}

#[gpui::test]
fn the_keyboard_alone_reaches_the_slide_words_from_the_name(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-keyboard", &two_entries());
    page.click("row-Notices");
    page.focus_text(Slot::Name);
    let editor = page.editor();
    let area = editor.read_with(page.cx, |editor, _| {
        editor.input_of(Slot::Body(slide_id(1))).expect("drawn")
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
    let entries = [("Notices", content(vec![words(1, "One"), picture(2)]))];
    let mut page = open(cx, "presentations-large", &entries);
    page.click("row-Notices");
    page.cx.simulate_resize(size(px(1366.0), px(768.0)));
    let shell = page.shell.clone();
    shell.update(page.cx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    page.editor();

    let pane = page.cx.debug_bounds("reusable-detail").expect("pane");
    for selector in [
        "reusable-entry-name",
        "reusable-purpose",
        "reusable-card-1",
        "reusable-slide-1-1",
        "reusable-card-2",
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

impl Page<'_> {
    /// Renames the entry behind the page's back.
    fn rename_stored(&mut self, id: GeneralPresentationId, name: &str) {
        let read = self
            .slot
            .with(|storage| storage.general_presentation_history(id));
        let history = self
            .cx
            .foreground_executor()
            .block_test(read.expect("open"))
            .expect("history");
        let head = history.last().expect("a head").id;
        let session = HistorySessionId::from_entity(entity(99));
        let renamed = self.slot.with(|storage| {
            storage.rename_general_presentation(id, name.to_owned(), session, head)
        });
        self.cx
            .foreground_executor()
            .block_test(renamed.expect("open"))
            .expect("renamed");
    }
}
