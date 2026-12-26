//! Behaviour of Library → General Presentations through the shell that hosts
//! it, over a real parish store.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{
        GeneralPresentationId, HistorySessionId, ManagedAssetId, MassItemId, MassSectionId,
        PresentationSlideId, RevisionId,
    },
    mass_planning::{
        CelebrationDetails, Evaluation, Inclusion, ItemContent, LinkedEntry, Outcome, PlanDetails,
        PlanItem, PlanItemParts, Reason, Requirement, Schedule, TemplateItem, TemplateItemKind,
        TitleCue,
    },
    mass_sections::{MassSections, SectionDraft},
    reusable_content::{PresentationContent, PresentationSlide, ReferenceKind, SlideContent},
    themes::{Background, FocalPoint, Rgb, ordo_black},
};
use gpui::{App, Entity, Task, TestAppContext, VisualTestContext, px, size};
use storage::{
    AssetUpload, GeneralPresentationContent, GeneralPresentationList, MassPlanContent, StorageError,
};
use ui::environment::{EnvironmentChange, InterfaceScale};

use super::{
    PresentationEditor, Presentations, PresentationsBrowser, editor::Slot,
    pictures::MOST_SHOWN_PICTURES,
};
use crate::{
    edit_session::SaveState,
    library::{
        browser::{Damaged, Listing, Revisions, Source, State},
        saving::{Head, Saving},
    },
    shell::{ShellView, rail::Destination, tests::recovery_startup::use_projector},
    songs::{
        StorageSlot,
        choirs::tests::{click, open_parish, open_store, present, temp_dir, wait},
        import_review::{FilePicker, tests::ScriptedPicker},
        lyrics::tests::{dialog, entity, toasts},
    },
    themes::{
        runtime::StoreFuture,
        tests::{png, store_default},
    },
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

    /// The whole of the part named `selector` is inside the detail pane.
    #[track_caller]
    fn assert_shown(&mut self, selector: String) {
        let pane = self.cx.debug_bounds("reusable-detail").expect("pane");
        let part = self.cx.debug_bounds(selector.clone().leak());
        let part = part.expect("drawn");
        assert!(
            part.top() >= pane.top() && part.bottom() <= pane.bottom(),
            "{selector} is off the window: {part:?} in {pane:?}"
        );
    }

    /// Adds an entry behind the page's back and lists it.
    fn add_stored(&mut self, name: &str, content: PresentationContent) {
        let state = GeneralPresentationContent {
            name: name.to_owned(),
            content,
        };
        let created = self
            .slot
            .with(|storage| storage.create_general_presentation(state));
        self.cx
            .foreground_executor()
            .block_test(created.expect("open"))
            .expect("created");
        let listed = self.stored().entries.len();
        self.use_source(Rc::new(self.slot.clone()));
        self.wait_listed(listed);
    }

    /// Makes an earlier revision of a Mass plan, and only that one, link the
    /// entry `name`.
    fn link_in_an_old_plan_revision(&mut self, name: &str) {
        let stored = self.stored();
        let mut records = stored.entries.iter();
        let record = records
            .find(|record| record.entry.name() == name)
            .expect("stored");
        let (entry, revision) = (record.entry.id(), record.entry.revision());
        let section = MassSectionId::from_entity(entity(60));
        let kind = TemplateItemKind::GeneralPresentation { entry };
        let linked = TemplateItem::new(
            MassItemId::from_entity(entity(61)),
            "Linked",
            Requirement::Optional,
            kind,
        )
        .expect("item");
        let item = PlanItem::restore(PlanItemParts {
            id: linked.id(),
            title: linked.title().into(),
            own_title: false,
            requirement: linked.requirement().clone(),
            inclusion: Inclusion::new(Evaluation {
                outcome: Outcome::Included,
                reason: Reason::Unconditional,
            }),
            theme: None,
            needs_review: false,
            content: ItemContent::from(linked.kind()),
        })
        .expect("plan item");
        let sections =
            || MassSections::new(vec![SectionDraft::new(section, "Gathering")]).expect("sections");
        let mut with_item = sections();
        with_item.add_item(section, 0, item).expect("added");
        let date = CivilDate::parse("2026-12-25").expect("date");
        let content = MassPlanContent {
            schedule: Schedule {
                date,
                time: CivilTime::new(9, 30).expect("time"),
                anticipated: false,
            },
            language: "English".to_owned(),
            details: PlanDetails::default(),
            template: None,
            title_cue: TitleCue::default(),
            sections: with_item,
            bindings: [(LinkedEntry::Presentation(entry), revision)].into(),
        };
        let without = MassPlanContent {
            sections: sections(),
            bindings: Default::default(),
            ..content.clone()
        };
        let details = CelebrationDetails::new(date, "Christmas");
        let celebrated = self
            .slot
            .with(|storage| storage.create_celebration(details));
        let celebration = self
            .cx
            .foreground_executor()
            .block_test(celebrated.expect("open"))
            .expect("Celebration")
            .celebration
            .id();
        let planned = self
            .slot
            .with(|storage| storage.create_mass_plan(celebration, content));
        let plan = self
            .cx
            .foreground_executor()
            .block_test(planned.expect("open"))
            .expect("plan")
            .plan;
        let session = HistorySessionId::from_entity(entity(62));
        let saved = self
            .slot
            .with(|storage| storage.save_mass_plan(plan.id(), without, session, plan.revision()));
        self.cx
            .foreground_executor()
            .block_test(saved.expect("open"))
            .expect("saved");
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

/// The real store, with content saves that can be held back or made to fail.
struct Failing(
    StorageSlot,
    Cell<usize>,
    /// While set, a save or a picture read is not answered until its sender is
    /// dropped.
    RefCell<Option<async_channel::Receiver<()>>>,
    /// How many pictures have been asked for.
    Cell<usize>,
);

impl Failing {
    fn new(slot: StorageSlot, failures: usize) -> Self {
        Self(slot, Cell::new(failures), RefCell::new(None), Cell::new(0))
    }

    /// Holds saves and reads until what this answers is dropped.
    fn hold(&self) -> async_channel::Sender<()> {
        let (held, shut) = async_channel::bounded(1);
        *self.2.borrow_mut() = Some(shut);
        held
    }
}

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
        let (held, left) = (self.2.borrow().clone(), self.1.get());
        let answer: StoreFuture<Head<PresentationContent>> = if left > 0 {
            self.1.set(left - 1);
            Box::pin(async { Err(StorageError::Busy) })
        } else {
            Source::<Presentations>::save(&self.0, id, content, session, expected)
        };
        Box::pin(async move {
            if let Some(held) = held {
                let _ = held.recv().await;
            }
            answer.await
        })
    }

    fn save_picture(
        &self,
        id: GeneralPresentationId,
        content: PresentationContent,
        slide: PresentationSlideId,
        picture: AssetUpload,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<PresentationContent>> {
        let (held, left) = (self.2.borrow().clone(), self.1.get());
        let answer: StoreFuture<Head<PresentationContent>> = if left > 0 {
            self.1.set(left - 1);
            Box::pin(async { Err(StorageError::Busy) })
        } else {
            Source::<Presentations>::save_picture(
                &self.0, id, content, slide, picture, session, expected,
            )
        };
        Box::pin(async move {
            if let Some(held) = held {
                let _ = held.recv().await;
            }
            answer.await
        })
    }

    fn read_picture(&self, asset: ManagedAssetId) -> StoreFuture<Vec<u8>> {
        self.3.set(self.3.get() + 1);
        let held = self.2.borrow().clone();
        let answer = Source::<Presentations>::read_picture(&self.0, asset);
        Box::pin(async move {
            if let Some(held) = held {
                let _ = held.recv().await;
            }
            answer.await
        })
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
fn the_keyboard_goes_with_a_slide_moved_by_button_also_to_either_end(cx: &mut TestAppContext) {
    let slides = vec![words(1, "One"), words(2, "Two"), words(3, "Three")];
    let entries = [("Notices", content(slides))];
    let mut page = open(cx, "presentations-move-keys", &entries);
    page.cx.simulate_resize(size(px(1600.0), px(3000.0)));
    page.click("row-Notices");
    page.editor();

    // The last card's button is the one found: the third Slide goes to the
    // middle and keeps **Move up**, then to the top, where **Move down** of the
    // same Slide takes over, and back.
    page.click("button-Move up");
    page.wait_slides("Notices", &["One", "Three", "Two"]);
    press(page.cx, "enter");
    page.wait_slides("Notices", &["Three", "One", "Two"]);
    press(page.cx, "enter");
    page.wait_slides("Notices", &["One", "Three", "Two"]);
    press(page.cx, "enter");
    page.wait_slides("Notices", &["One", "Two", "Three"]);
    press(page.cx, "enter");
    page.wait_slides("Notices", &["One", "Three", "Two"]);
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
    let source = Failing::new(page.slot.clone(), usize::MAX);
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

#[gpui::test]
fn a_slide_added_in_the_middle_brings_the_keyboard_into_view(cx: &mut TestAppContext) {
    let slides = vec![words(1, "One"), words(2, "Two"), words(3, "Three")];
    let mut page = open(cx, "presentations-reveal", &[("Notices", content(slides))]);
    page.click("row-Notices");
    page.cx.simulate_resize(size(px(1366.0), px(768.0)));
    page.replace(Slot::Body(slide_id(1)), "First");
    page.let_toasts_go();

    page.focus_text(Slot::SlideTime(slide_id(3)));
    let last = slide_id(3).entity();
    page.assert_shown(format!("reusable-part-reusable-time-{last}"));
    press(page.cx, "tab");
    page.assert_shown("reusable-part-reusable-add-slide-row".to_owned());
    press(page.cx, "enter");
    page.wait_slides("Notices", &["First", "", "Two", "Three"]);
    settle(page.cx);

    let added = page.stored_of("Notices").slides[1].id.entity();
    page.assert_shown(format!("reusable-part-reusable-body-{added}"));
    page.close();
}

#[gpui::test]
fn a_new_slide_goes_below_the_one_clicked_into(cx: &mut TestAppContext) {
    let entries = [("Notices", content(vec![words(1, "One"), words(2, "Two")]))];
    let mut page = open(cx, "presentations-clicked", &entries);
    page.cx.simulate_resize(size(px(1600.0), px(3000.0)));
    page.click("row-Notices");
    page.replace(Slot::Body(slide_id(2)), "Second");

    page.click(&format!("reusable-time-{}", slide_id(1).entity()));
    page.click("button-Add text Slide");
    page.wait_slides("Notices", &["One", "", "Second"]);
    page.close();
}

#[gpui::test]
fn the_keyboard_stays_with_the_entry_after_a_move_and_a_removal(cx: &mut TestAppContext) {
    let entries = [("Notices", content(vec![words(1, "One"), words(2, "Two")]))];
    let mut page = open(cx, "presentations-focus", &entries);
    page.cx.simulate_resize(size(px(1600.0), px(3000.0)));
    page.click("row-Notices");
    page.editor();

    page.click("button-Move up");
    page.wait_slides("Notices", &["Two", "One"]);
    press(page.cx, "ctrl-z");
    page.wait_slides("Notices", &["One", "Two"]);

    page.wait_saved();
    page.let_toasts_go();
    page.click("button-Remove");
    page.wait_slides("Notices", &["One"]);
    press(page.cx, "ctrl-z");
    page.wait_slides("Notices", &["One", "Two"]);
    page.close();
}

#[gpui::test]
fn a_refused_time_keeps_the_last_one_that_was_stored(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-refused", &two_entries());
    page.cx.simulate_resize(size(px(1600.0), px(2000.0)));
    page.click("row-Notices");
    let slide = slide_id(1);
    let whole = Some("Type a whole number of seconds, 1 or more.");

    page.replace(Slot::Time, "15s");
    assert_eq!(page.reason(Slot::Time), whole);
    page.focus_text(Slot::Time);
    press(page.cx, "backspace");
    assert_eq!(page.reason(Slot::Time), whole);
    page.replace(Slot::SlideTime(slide), "20s");
    assert_eq!(page.reason(Slot::SlideTime(slide)), whole);
    page.focus_text(Slot::Purpose);
    page.wait_saved();
    let stored = page.stored_of("Notices");
    assert_eq!(stored.auto_play_seconds, 15);
    assert_eq!(stored.slides[0].auto_play_seconds, Some(20));

    page.replace(Slot::SlideTime(slide), "+5");
    assert_eq!(page.reason(Slot::SlideTime(slide)), whole);
    page.replace(Slot::Time, "99999999999");
    assert_eq!(
        page.reason(Slot::Time),
        Some("That is more seconds than Ordo can hold.")
    );
    page.close();
}

#[gpui::test]
fn long_text_is_divided_as_in_a_mass_and_not_said_to_overflow(cx: &mut TestAppContext) {
    let body = "Lord, have mercy on us. ".repeat(60);
    let entries = [("Notices", content(vec![words(1, &body)]))];
    let mut page = open(cx, "presentations-divided", &entries);
    page.click("row-Notices");
    page.editor();

    page.wait_present("reusable-slide-1-2");
    assert!(!present(page.cx, "reusable-trouble-1-1"));
    assert!(!present(page.cx, "reusable-trouble-1-2"));
    assert_eq!(page.text(Slot::Body(slide_id(1))), body);
    page.close();
}

#[gpui::test]
fn an_entry_with_no_slides_says_so(cx: &mut TestAppContext) {
    let entries = [("Notices", content(Vec::new()))];
    let mut page = open(cx, "presentations-none", &entries);
    page.click("row-Notices");
    page.editor();
    page.wait_present("reusable-no-slides");
    page.close();
}

#[gpui::test]
fn a_stored_picture_is_kept_through_edits_copies_removal_and_history(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-stored-picture", &[]);
    let settings = ordo_black().settings().with_background(Background::Image {
        asset: ManagedAssetId::from_entity(entity(3)),
        focal: FocalPoint::new(50, 50).expect("percent"),
        overlay: None,
        fallback: Rgb { r: 1, g: 2, b: 3 },
    });
    let theme = store_default(page.cx, &page.slot, settings, Some(png()));
    let mut pictured = picture(2);
    pictured.content = SlideContent::Image {
        image: Some(theme.background.expect("stored").id),
        header: Some("Welcome".to_owned()),
        caption: Some("Fiesta".to_owned()),
        description: Some("The church".to_owned()),
    };
    page.add_stored("Notices", content(vec![words(1, "One"), pictured.clone()]));
    page.cx.simulate_resize(size(px(1600.0), px(3000.0)));
    page.click("row-Notices");
    page.editor();
    assert!(!present(page.cx, "reusable-no-picture-2"));

    page.replace(Slot::Body(slide_id(1)), "First");
    page.wait_saved();
    assert_eq!(page.stored_of("Notices").slides[1], pictured);

    page.let_toasts_go();
    page.click("reusable-history");
    page.wait_dialog("History");
    page.wait_present("history-session-1");
    page.click("history-session-1");
    page.click("history-revision-1-0");
    page.wait_present("entry-change-0");
    page.click("button-Restore this version");
    page.click("button-Restore entire entry");
    page.wait_slides("Notices", &["One", ""]);
    assert_eq!(page.stored_of("Notices").slides[1], pictured);

    page.let_toasts_go();
    page.editor();
    page.click("button-Remove");
    page.wait_slides("Notices", &["One"]);
    page.click("button-Undo");
    page.wait_slides("Notices", &["One", ""]);
    assert_eq!(page.stored_of("Notices").slides[1], pictured);

    page.wait_saved();
    page.let_toasts_go();
    page.choose("Notices", 0);
    page.wait_dialog("Duplicate Notices");
    press(page.cx, "enter");
    page.wait_toast("Created Notices (copy).");
    let copy = page.stored_of("Notices (copy)");
    assert_eq!(copy.slides[1].content, pictured.content);
    assert_eq!(copy.slides[1].auto_play_seconds, pictured.auto_play_seconds);
    page.close();
}

#[gpui::test]
fn an_entry_only_an_old_plan_revision_links_cannot_be_deleted(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-linked", &two_entries());
    page.link_in_an_old_plan_revision("Notices");
    page.click("row-Notices");
    page.editor();
    page.choose("Notices", 1);
    page.wait_toast("Archived Notices. Mass plans that use it keep it.");
    page.let_toasts_go();
    page.click("button-Show archived");
    page.click("row-Notices");
    page.editor();

    page.choose("Notices", 2);
    page.wait_dialog("Delete Notices permanently?");
    assert!(!present(page.cx, "button-Delete permanently"));
    page.click("button-Cancel");
    assert_eq!(page.stored().entries.len(), 2);
    page.close();
}

/// The real store, in which one entry can't be read.
struct Unreadable(StorageSlot, GeneralPresentationId);

impl Source<Presentations> for Unreadable {
    fn list(&self) -> StoreFuture<Listing<Presentations>> {
        let (listed, damaged) = (Source::<Presentations>::list(&self.0), self.1);
        Box::pin(async move {
            let mut listing = listed.await?;
            let found = listing.entries.iter().position(|entry| entry.id == damaged);
            if let Some(at) = found {
                let entry = listing.entries.remove(at);
                listing.damaged.push(Damaged {
                    id: entry.id,
                    archived: entry.archived,
                });
            }
            Ok(listing)
        })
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
fn an_unreadable_entry_is_said_and_can_still_be_archived(cx: &mut TestAppContext) {
    let entries = [("Notices", content(vec![words(1, "One")]))];
    let mut page = open(cx, "presentations-damaged", &entries);
    let id = page.id_of("Notices");
    page.use_source(Rc::new(Unreadable(page.slot.clone(), id)));
    page.wait_listed(0);
    page.click("button-Show archived");
    page.click("row-This entry can\u{2019}t be read");
    page.wait_present("reusable-damaged");

    page.click("button-Archive");
    let short = id.to_string()[..8].to_owned();
    page.wait_toast(&format!(
        "Archived unreadable entry {short}. Mass plans that use it keep it."
    ));
    page.close();
}

#[gpui::test]
fn a_save_that_fails_late_opens_nothing_over_the_presenter(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-late", &two_entries());
    use_projector(&page.shell, page.cx);
    let source = Rc::new(Failing::new(page.slot.clone(), usize::MAX));
    page.use_source(source.clone());
    page.wait_listed(2);
    page.click("row-Notices");
    let (held, shut) = async_channel::bounded::<()>(1);
    *source.2.borrow_mut() = Some(shut);
    page.replace(Slot::Body(slide_id(1)), "Mine.");
    page.click("row-Thanks");
    page.click("button-Present");
    page.click("primary-action");

    drop(held);
    settle(page.cx);
    assert_eq!(page.dialog(), None);
    press(page.cx, "space");
    let shell = page.shell.clone();
    let live = shell.read_with(page.cx, |shell, cx| {
        let presenter = shell.presenter().expect("the Presenter is open");
        presenter.read(cx).engine().state().live()
    });
    assert_eq!(live, presentation::state::LiveState::Live);
    page.end_presentation();
    assert_eq!(page.text(Slot::Body(slide_id(1))), "Mine.");
    page.close();
}

fn image_of(content: &PresentationContent, at: usize) -> Option<ManagedAssetId> {
    match content.slides.get(at).map(|slide| &slide.content) {
        Some(SlideContent::Image { image, .. }) => *image,
        other => panic!("not an image Slide: {other:?}"),
    }
}

/// Answers each pick once its path is sent.
#[derive(Default)]
struct Later(RefCell<VecDeque<async_channel::Receiver<PathBuf>>>);

impl FilePicker for Later {
    fn pick(&self, _: bool, cx: &mut App) -> Task<Option<Vec<PathBuf>>> {
        let next = self.0.borrow_mut().pop_front();
        cx.spawn(async move |_| match next {
            Some(next) => next.recv().await.ok().map(|path| vec![path]),
            None => None,
        })
    }
}

impl Page<'_> {
    fn use_picker(&mut self, picker: Rc<dyn FilePicker>) {
        let shell = self.shell.clone();
        shell.update(self.cx, |shell, cx| shell.set_picker(picker, cx));
    }

    fn script(&mut self, answers: Vec<Option<PathBuf>>) -> Rc<ScriptedPicker> {
        let picker = Rc::new(ScriptedPicker::default());
        let answers = answers.into_iter().map(|path| path.map(|path| vec![path]));
        picker.answers.borrow_mut().extend(answers);
        self.use_picker(picker.clone());
        picker
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.join(name);
        std::fs::write(&path, bytes).expect("written");
        path
    }

    /// Presses the picture button of an image Slide from its header field.
    fn choose_picture(&mut self, id: PresentationSlideId) {
        self.focus_text(Slot::Header(id));
        press(self.cx, "shift-tab");
        press(self.cx, "enter");
    }

    /// Waits until the stored picture of the Slide at `at` passes `done`.
    #[track_caller]
    fn wait_picture(
        &mut self,
        name: &str,
        at: usize,
        done: impl Fn(Option<ManagedAssetId>) -> bool,
    ) -> Option<ManagedAssetId> {
        let mut seen = None;
        for _ in 0..400 {
            settle(self.cx);
            seen = image_of(&self.stored_of(name), at);
            if done(seen) {
                return seen;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("the stored picture stayed {seen:?}");
    }

    fn revisions(&mut self, name: &str) -> usize {
        let id = self.id_of(name);
        let read = self
            .slot
            .with(|storage| storage.general_presentation_history(id));
        let history = self
            .cx
            .foreground_executor()
            .block_test(read.expect("open"));
        history.expect("history").len()
    }
}

#[gpui::test]
fn a_picture_is_chosen_replaced_and_brought_back_by_undo(cx: &mut TestAppContext) {
    let entries = [("Notices", content(vec![words(1, "One"), picture(2)]))];
    let mut page = open(cx, "presentations-choose", &entries);
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    let file = page.file("church.png", &png());
    page.script(vec![Some(file.clone()), Some(file)]);
    page.click("row-Notices");

    page.choose_picture(slide_id(2));
    let first = page.wait_picture("Notices", 1, |image| image.is_some());
    page.wait_present("reusable-slide-2-1");
    assert!(!present(page.cx, "reusable-no-picture-2"));

    page.wait_saved();
    page.choose_picture(slide_id(2));
    page.wait_picture("Notices", 1, |image| image != first);
    page.wait_saved();

    press(page.cx, "ctrl-z");
    page.wait_picture("Notices", 1, |image| image == first);
    page.wait_saved();
    press(page.cx, "ctrl-z");
    page.wait_picture("Notices", 1, |image| image.is_none());
    page.wait_present("reusable-no-picture-2");
    page.close();
}

#[gpui::test]
fn a_refused_file_is_said_and_cancel_changes_nothing(cx: &mut TestAppContext) {
    let entries = [("Notices", content(vec![picture(1)]))];
    let mut page = open(cx, "presentations-refused-time", &entries);
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    let file = page.file("notes.png", b"not a picture");
    let picker = page.script(vec![Some(file), None]);
    page.click("row-Notices");

    page.choose_picture(slide_id(1));
    page.wait_present("reusable-refusal-1");
    page.choose_picture(slide_id(1));

    assert_eq!(picker.asked.get(), 2);
    assert_eq!(image_of(&page.stored_of("Notices"), 0), None);
    assert_eq!(page.revisions("Notices"), 1);
    page.close();
}

#[gpui::test]
fn words_typed_while_a_picture_is_stored_are_kept(cx: &mut TestAppContext) {
    let entries = [("Notices", content(vec![picture(1)]))];
    let mut page = open(cx, "presentations-storing", &entries);
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    let source = Rc::new(Failing::new(page.slot.clone(), 0));
    page.use_source(source.clone());
    page.wait_listed(1);
    let file = page.file("church.png", &png());
    page.script(vec![Some(file)]);
    page.click("row-Notices");
    let (held, shut) = async_channel::bounded::<()>(1);
    *source.2.borrow_mut() = Some(shut);

    page.choose_picture(slide_id(1));
    page.wait_present("reusable-storing-1");
    page.replace(Slot::Caption(slide_id(1)), "Typed meanwhile");
    *source.2.borrow_mut() = None;
    drop(held);

    page.wait_stored(|stored| {
        matches!(
            &stored[0].content.slides[0].content,
            SlideContent::Image {
                image: Some(_),
                caption: Some(caption),
                ..
            } if caption == "Typed meanwhile"
        )
    });
    page.close();
}

#[gpui::test]
fn a_picture_answered_after_leaving_or_present_is_dropped(cx: &mut TestAppContext) {
    let entries = [
        ("Notices", content(vec![picture(1)])),
        ("Thanks", content(vec![words(2, "Thank you.")])),
    ];
    let mut page = open(cx, "presentations-late-picture", &entries);
    use_projector(&page.shell, page.cx);
    page.cx.simulate_resize(size(px(1600.0), px(1400.0)));
    let file = page.file("church.png", &png());
    let picker = Rc::new(Later::default());
    let (first, answer) = async_channel::bounded(1);
    picker.0.borrow_mut().push_back(answer);
    let (second, answer) = async_channel::bounded(1);
    picker.0.borrow_mut().push_back(answer);
    page.use_picker(picker);

    page.click("row-Notices");
    page.choose_picture(slide_id(1));
    page.click("row-Thanks");
    page.editor();
    // Nothing may be waiting for the first answer any more.
    let _ = first.try_send(file.clone());
    settle(page.cx);

    page.click("row-Notices");
    page.choose_picture(slide_id(1));
    page.click("button-Present");
    page.click("primary-action");
    let _ = second.try_send(file);
    settle(page.cx);
    page.end_presentation();

    assert_eq!(image_of(&page.stored_of("Notices"), 0), None);
    assert_eq!(page.revisions("Notices"), 1);
    page.close();
}

#[gpui::test]
fn an_image_slide_is_added_and_its_texts_are_stored(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-add-image", &two_entries());
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    page.click("row-Notices");
    page.focus_text(Slot::SlideTime(slide_id(1)));
    press(page.cx, "tab");
    press(page.cx, "tab");
    press(page.cx, "enter");
    page.wait_stored(|stored| stored[0].content.slides.len() == 2);

    let added = page.stored_of("Notices").slides[1].id;
    let editor = page.editor();
    let header = editor.read_with(page.cx, |editor, _| {
        editor.input_of(Slot::Header(added)).expect("drawn")
    });
    assert!(page.cx.update(|window, cx| header.is_focused(window, cx)));
    page.replace(Slot::Caption(added), "Fiesta");
    page.replace(Slot::Description(added), "The church");

    let expected = SlideContent::Image {
        image: None,
        header: None,
        caption: Some("Fiesta".to_owned()),
        description: Some("The church".to_owned()),
    };
    page.wait_stored(|stored| stored[0].content.slides[1].content == expected);
    page.close();
}

#[gpui::test]
fn a_picture_missing_from_storage_is_said_on_the_slide(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-missing", &[]);
    let settings = ordo_black().settings().with_background(Background::Image {
        asset: ManagedAssetId::from_entity(entity(3)),
        focal: FocalPoint::new(50, 50).expect("percent"),
        overlay: None,
        fallback: Rgb { r: 1, g: 2, b: 3 },
    });
    let theme = store_default(page.cx, &page.slot, settings, Some(png()));
    let asset = theme.background.expect("stored").id;
    let mut pictured = picture(1);
    if let SlideContent::Image { image, .. } = &mut pictured.content {
        *image = Some(asset);
    }
    page.add_stored("Notices", content(vec![pictured]));
    std::fs::remove_file(page.dir.join("assets").join(asset.to_string())).expect("removed");

    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    page.click("row-Notices");
    page.wait_present("reusable-picture-trouble-1");
    page.close();
}

#[gpui::test]
fn only_the_pictures_on_screen_are_decoded_up_to_the_limit(cx: &mut TestAppContext) {
    let slides: Vec<PresentationSlide> = (1..=10).map(picture).collect();
    let mut page = open(cx, "presentations-many", &[("Notices", content(slides))]);
    let id = page.id_of("Notices");
    for n in 1..=10 {
        let read = page.slot.with(|storage| storage.general_presentation(id));
        let entry = page
            .cx
            .foreground_executor()
            .block_test(read.expect("open"));
        let entry = entry.expect("read").entry;
        let upload = AssetUpload {
            bytes: png(),
            media_type: "image/png".to_owned(),
        };
        let saved = page.slot.with(|storage| {
            storage.save_general_presentation_picture(
                id,
                entry.content().clone(),
                slide_id(n),
                upload,
                HistorySessionId::from_entity(entity(99)),
                entry.revision(),
            )
        });
        let saved = page
            .cx
            .foreground_executor()
            .block_test(saved.expect("open"));
        saved.expect("saved");
    }
    page.use_source(Rc::new(page.slot.clone()));
    page.wait_listed(1);
    page.cx.simulate_resize(size(px(1366.0), px(768.0)));
    page.click("row-Notices");

    page.wait_present("reusable-slide-1-1");
    let editor = page.editor();
    let few = editor.read_with(page.cx, |editor, _| editor.decoded_pictures());
    assert!((1..MOST_SHOWN_PICTURES).contains(&few), "{few} decoded");

    page.cx.simulate_resize(size(px(1600.0), px(20_000.0)));
    wait(page.cx, |cx| {
        settle(cx);
        editor.read_with(cx, |editor, _| editor.decoded_pictures()) == MOST_SHOWN_PICTURES
    });
    page.close();
}

#[gpui::test]
fn the_picture_controls_are_inside_the_pane_at_200_percent(cx: &mut TestAppContext) {
    let entries = [("Notices", content(vec![picture(1)]))];
    let mut page = open(cx, "presentations-picture-large", &entries);
    page.click("row-Notices");
    page.cx.simulate_resize(size(px(1366.0), px(768.0)));
    let shell = page.shell.clone();
    shell.update(page.cx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    page.editor();
    page.focus_text(Slot::Header(slide_id(1)));
    press(page.cx, "shift-tab");

    let button = format!("reusable-part-reusable-picture-{}", slide_id(1).entity());
    page.assert_shown(button);
    page.close();
}

impl Page<'_> {
    /// Stores `bytes` as the picture of Slide `n` of `name`, behind the page's
    /// back.
    fn store_picture(&mut self, name: &str, n: u8, bytes: Vec<u8>) -> ManagedAssetId {
        let id = self.id_of(name);
        let read = self.slot.with(|storage| storage.general_presentation(id));
        let entry = self
            .cx
            .foreground_executor()
            .block_test(read.expect("open"));
        let entry = entry.expect("read").entry;
        let upload = AssetUpload {
            bytes,
            media_type: "image/png".to_owned(),
        };
        let saved = self.slot.with(|storage| {
            storage.save_general_presentation_picture(
                id,
                entry.content().clone(),
                slide_id(n),
                upload,
                HistorySessionId::from_entity(entity(99)),
                entry.revision(),
            )
        });
        let saved = self
            .cx
            .foreground_executor()
            .block_test(saved.expect("open"));
        saved.expect("saved");
        let stored = self.stored_of(name);
        let at = stored
            .slides
            .iter()
            .position(|slide| slide.id == slide_id(n));
        image_of(&stored, at.expect("held")).expect("a picture")
    }

    fn asset_files(&self) -> usize {
        std::fs::read_dir(self.dir.join("assets"))
            .expect("assets")
            .filter(|entry| entry.as_ref().expect("entry").path().is_file())
            .count()
    }

    /// Opens "Notices" over a source that fails `failures` saves and chooses a
    /// picture for its Slide 1, which is then not stored.
    fn fail_to_store_a_picture(&mut self, failures: usize) -> Rc<ScriptedPicker> {
        self.cx.simulate_resize(size(px(1600.0), px(2400.0)));
        let source = Rc::new(Failing::new(self.slot.clone(), failures));
        self.use_source(source);
        self.wait_listed(2);
        let file = self.file("church.png", &png());
        let picker = self.script(vec![Some(file)]);
        self.click("row-Notices");
        self.choose_picture(slide_id(1));
        self.wait_present("reusable-unstored-1");
        self.let_toasts_go();
        picker
    }
}

/// An entry with one image Slide, and another beside it.
fn pictured_entries() -> [(&'static str, PresentationContent); 2] {
    [
        ("Notices", content(vec![picture(1)])),
        ("Thanks", content(vec![words(2, "Thank you.")])),
    ]
}

#[gpui::test]
fn a_picture_that_cannot_be_stored_is_said_and_stored_by_retry(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-picture-retry", &pictured_entries());
    let picker = page.fail_to_store_a_picture(1);
    assert!(!present(page.cx, "reusable-storing-1"));

    page.choose_picture(slide_id(1));
    page.wait_toast("Couldn\u{2019}t save. Retry the save first.");
    assert_eq!(picker.asked.get(), 1);
    page.let_toasts_go();

    page.click("button-Retry save");
    page.wait_picture("Notices", 0, |image| image.is_some());
    page.wait_saved();
    assert_eq!(page.asset_files(), 1);
    page.close();
}

#[gpui::test]
fn saving_without_the_picture_keeps_the_words(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-picture-without", &pictured_entries());
    page.fail_to_store_a_picture(1);
    page.replace(Slot::Caption(slide_id(1)), "Kept");

    page.click("button-Save without the picture");

    page.wait_stored(|stored| {
        matches!(
            &stored[0].content.slides[0].content,
            SlideContent::Image {
                image: None,
                caption: Some(caption),
                ..
            } if caption == "Kept"
        )
    });
    page.wait_saved();
    page.wait_present("reusable-no-picture-1");
    assert!(!present(page.cx, "reusable-unstored-1"));
    assert_eq!(page.asset_files(), 0);
    page.close();
}

#[gpui::test]
fn saving_without_a_replacement_keeps_the_picture_the_slide_had(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-picture-kept", &pictured_entries());
    let had = page.store_picture("Notices", 1, png());
    page.fail_to_store_a_picture(1);

    page.click("button-Save without the picture");

    page.wait_saved();
    assert_eq!(image_of(&page.stored_of("Notices"), 0), Some(had));
    page.wait_present("reusable-slide-1-1");
    assert_eq!(page.asset_files(), 1);
    page.close();
}

#[gpui::test]
fn a_picture_chosen_over_a_newer_revision_can_only_be_discarded(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-picture-conflict", &pictured_entries());
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    let file = page.file("church.png", &png());
    page.script(vec![Some(file)]);
    page.click("row-Notices");
    page.editor();
    let id = page.id_of("Notices");
    page.rename_stored(id, "Elsewhere");

    page.choose_picture(slide_id(1));
    page.wait_present("reusable-unstored-1");
    assert!(!present(page.cx, "button-Save without the picture"));
    page.let_toasts_go();
    page.click("button-Discard my changes and reload");

    page.wait_present("reusable-no-picture-1");
    assert_eq!(image_of(&page.stored_of("Elsewhere"), 0), None);
    assert_eq!(page.asset_files(), 0);
    page.close();
}

#[gpui::test]
fn leaving_without_saving_drops_the_picture(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-picture-leave", &pictured_entries());
    page.fail_to_store_a_picture(usize::MAX);

    page.click("row-Thanks");
    page.wait_dialog("Couldn\u{2019}t save");
    page.click("button-Leave without saving");
    page.editor();

    assert_eq!(image_of(&page.stored_of("Notices"), 0), None);
    assert_eq!(page.asset_files(), 0);
    page.close();
}

#[gpui::test]
fn redo_brings_back_the_stored_picture_without_storing_it_again(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-picture-redo", &pictured_entries());
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    let file = page.file("church.png", &png());
    page.script(vec![Some(file)]);
    page.click("row-Notices");
    page.choose_picture(slide_id(1));
    let first = page.wait_picture("Notices", 0, |image| image.is_some());
    page.wait_saved();

    press(page.cx, "ctrl-z");
    page.wait_picture("Notices", 0, |image| image.is_none());
    page.wait_saved();
    press(page.cx, "ctrl-y");
    page.wait_picture("Notices", 0, |image| image == first);
    page.wait_saved();

    assert_eq!(page.asset_files(), 1);
    page.close();
}

#[gpui::test]
fn a_slide_removed_while_its_picture_is_stored_stays_removed(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-picture-removed", &pictured_entries());
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    let source = Rc::new(Failing::new(page.slot.clone(), 0));
    page.use_source(source.clone());
    page.wait_listed(2);
    let file = page.file("church.png", &png());
    page.script(vec![Some(file)]);
    page.click("row-Notices");
    let held = source.hold();
    page.choose_picture(slide_id(1));
    page.wait_present("reusable-storing-1");
    page.let_toasts_go();

    page.click("button-Remove");
    *source.2.borrow_mut() = None;
    drop(held);

    page.wait_stored(|stored| stored[0].content.slides.is_empty());
    page.wait_saved();
    assert!(!present(page.cx, "button-Retry save"));
    page.close();
}

#[gpui::test]
fn quit_waits_for_the_picture_being_stored(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-picture-quit", &pictured_entries());
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    let source = Rc::new(Failing::new(page.slot.clone(), 0));
    page.use_source(source.clone());
    page.wait_listed(2);
    let file = page.file("church.png", &png());
    page.script(vec![Some(file)]);
    page.click("row-Notices");
    let held = source.hold();
    page.choose_picture(slide_id(1));
    page.wait_present("reusable-storing-1");
    page.let_toasts_go();
    let shell = page.shell.clone();
    let allowed = shell.update_in(page.cx, |shell, window, cx| shell.allow_close(window, cx));
    assert!(!allowed);
    settle(page.cx);

    // Nothing may settle after this, because the window closes.
    click(page.cx, "button-Quit");
    page.cx.run_until_parked();
    assert!(!shell.read_with(page.cx, |shell, _| shell.quit_confirmed()));
    *source.2.borrow_mut() = None;
    drop(held);
    wait(page.cx, |cx| {
        shell.read_with(cx, |shell, _| shell.quit_confirmed())
    });

    assert!(image_of(&page.stored_of("Notices"), 0).is_some());
    page.close();
}

#[gpui::test]
fn a_damaged_picture_file_is_said_on_the_slide(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-damaged-picture", &pictured_entries());
    let asset = page.store_picture("Notices", 1, png());
    std::fs::write(page.dir.join("assets").join(asset.to_string()), b"junk").expect("damaged");
    page.use_source(Rc::new(page.slot.clone()));
    page.wait_listed(2);

    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    page.click("row-Notices");

    page.wait_present("reusable-picture-trouble-1");
    page.close();
}

#[gpui::test]
fn a_picture_replaced_while_the_old_one_loads_is_the_one_shown(cx: &mut TestAppContext) {
    let mut page = open(cx, "presentations-replace-loading", &pictured_entries());
    let old = page.store_picture("Notices", 1, png());
    page.cx.simulate_resize(size(px(1600.0), px(2400.0)));
    let source = Rc::new(Failing::new(page.slot.clone(), 0));
    page.use_source(source.clone());
    page.wait_listed(2);
    let file = page.file("church.png", &png());
    page.script(vec![Some(file)]);
    let held = source.hold();
    page.click("row-Notices");
    page.wait_present("reusable-loading-1");

    page.choose_picture(slide_id(1));
    page.wait_present("reusable-storing-1");
    *source.2.borrow_mut() = None;
    drop(held);

    page.wait_picture("Notices", 0, |image| image != Some(old));
    let editor = page.editor();
    wait(page.cx, |cx| {
        settle(cx);
        !present(cx, "reusable-loading-1")
            && editor.read_with(cx, |editor, _| editor.decoded_pictures()) == 1
    });
    page.close();
}

#[gpui::test]
fn a_picture_at_the_edge_of_the_pane_is_read_once_and_stays(cx: &mut TestAppContext) {
    let slides: Vec<PresentationSlide> = (1..=4).map(picture).collect();
    let mut page = open(cx, "presentations-edge", &[("Notices", content(slides))]);
    for n in 1..=4 {
        page.store_picture("Notices", n, png());
    }
    let source = Rc::new(Failing::new(page.slot.clone(), 0));
    page.use_source(source.clone());
    page.wait_listed(1);
    page.cx.simulate_resize(size(px(1366.0), px(768.0)));
    page.click("row-Notices");
    page.editor();
    let loading = [
        "reusable-loading-1",
        "reusable-loading-2",
        "reusable-loading-3",
        "reusable-loading-4",
    ];

    for step in 0..40 {
        let pane = page.cx.debug_bounds("reusable-detail").expect("pane");
        page.cx.simulate_event(gpui::ScrollWheelEvent {
            position: pane.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-60.0))),
            ..Default::default()
        });
        wait(page.cx, |cx| {
            settle(cx);
            loading.into_iter().all(|selector| !present(cx, selector))
        });
        let read = source.3.get();
        settle(page.cx);
        settle(page.cx);
        assert_eq!(source.3.get(), read, "still reading after step {step}");
    }
    page.close();
}
