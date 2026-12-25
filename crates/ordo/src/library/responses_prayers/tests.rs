//! Behaviour of Library → Responses & Prayers through the shell that hosts it,
//! over a real parish store.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use domain::{
    identity::{ExchangeId, HistorySessionId, ResponseEntryId, RevisionId},
    private_text::PrivateText,
    projected_header::HeaderChoice,
    reusable_content::{
        Exchange, LiturgicalRole, Prompt, PromptSpeaker, ReferenceKind, Response, ResponseContent,
        ResponseSpeaker,
    },
    revisions::RevisionKind,
};
use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext, px, size};
use storage::{ResponseEntryContent, ResponseEntryList, StorageError};
use ui::environment::{EnvironmentChange, InterfaceScale};

mod editing;
mod history;

use super::{Responses, ResponsesBrowser};
use crate::{
    library::{
        browser::{Action, Damaged, Listing, Revisions, Source, State},
        saving::Head,
    },
    shell::{
        ShellView,
        rail::Destination,
        tests::recovery_startup::{interrupted_session, use_projector},
    },
    songs::{
        LibraryStore, StorageSlot,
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

fn content(prompt: Option<&str>, response: &str) -> ResponseContent {
    ResponseContent {
        role: LiturgicalRole::Greeting,
        language: "English".to_owned(),
        header: HeaderChoice::Inherit,
        exchanges: vec![Exchange {
            id: ExchangeId::from_entity(entity(1)),
            prompt: prompt.map(|text| Prompt {
                speaker: PromptSpeaker::Priest,
                text: PrivateText::from(text),
            }),
            response: Response {
                speaker: ResponseSpeaker::All,
                text: response.to_owned(),
            },
        }],
    }
}

/// The view over a fresh parish holding `entries`, the named ones in
/// `archived` retired.
fn open<'a>(
    cx: &'a mut TestAppContext,
    tag: &str,
    entries: &[(&str, ResponseContent)],
    archived: &[&str],
) -> Page<'a> {
    cx.executor().allow_parking();
    let dir = temp_dir(tag);
    let (slot, store) = open_parish(cx, &dir);
    for (name, content) in entries {
        let state = ResponseEntryContent {
            name: (*name).to_owned(),
            content: content.clone(),
        };
        let created = slot.with(|storage| storage.create_response_entry(state));
        let record = cx
            .foreground_executor()
            .block_test(created.expect("open"))
            .expect("created");
        if archived.contains(name) {
            let id = record.entry.id();
            let done = slot.with(|storage| storage.archive_response_entry(id));
            cx.foreground_executor()
                .block_test(done.expect("open"))
                .expect("archived");
        }
    }
    let (shell, cx) = open_store(cx, store);
    click(cx, "tab-1");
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
    fn browser(&mut self) -> Entity<ResponsesBrowser> {
        self.shell
            .read_with(self.cx, |shell, _| shell.prayers().clone())
    }

    fn wait_listed(&mut self, count: usize) {
        let browser = self.browser();
        wait(self.cx, |cx| {
            browser.read_with(cx, |browser, _| {
                *browser.state() == crate::library::browser::State::Ready
                    && browser.listing().entries.len() == count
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

    fn dialog(&mut self) -> Option<String> {
        dialog(&self.shell, self.cx)
    }

    fn click(&mut self, selector: &str) {
        click(self.cx, selector.to_owned().leak());
        settle(self.cx);
    }

    /// Presses **New** and types `name`.
    fn name_new(&mut self, name: &str) {
        self.click("reusable-new");
        self.cx.simulate_input(name);
        settle(self.cx);
    }

    fn stored(&mut self) -> ResponseEntryList {
        let listed = self.slot.with(|storage| storage.response_entries());
        self.cx
            .foreground_executor()
            .block_test(listed.expect("open"))
            .expect("listed")
    }

    fn id_of(&mut self, name: &str) -> ResponseEntryId {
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

    fn selected(&mut self) -> Option<ResponseEntryId> {
        let browser = self.browser();
        browser.read_with(self.cx, |browser, _| browser.selected())
    }

    fn drafting(&mut self) -> bool {
        let browser = self.browser();
        browser.read_with(self.cx, |browser, _| browser.drafting())
    }

    fn destination(&mut self) -> Destination {
        self.shell
            .read_with(self.cx, |shell, _| shell.destination())
    }

    /// Chooses row `at` of the menu of the selected entry `name`.
    fn choose(&mut self, name: &str, at: usize) {
        self.click(&format!("button-More actions for {name}"));
        self.click(&format!("choice-{at}"));
    }

    fn close(self) {
        close(self.cx, &self.slot, &self.dir);
    }
}

fn close(cx: &mut VisualTestContext, slot: &StorageSlot, dir: &Path) {
    cx.foreground_executor().block_test(slot.shutdown());
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn a_new_entry_is_stored_only_once_it_has_a_name(cx: &mut TestAppContext) {
    let mut page = open(cx, "prayers-new", &[], &[]);
    assert!(present(page.cx, "reusable-empty"));

    page.click("reusable-new");
    page.cx.simulate_keystrokes("enter");
    settle(page.cx);
    assert!(page.drafting());
    assert!(page.stored().entries.is_empty());

    page.cx.simulate_input("Greeting");
    page.cx.simulate_keystrokes("enter");
    page.wait_toast("Created Greeting.");

    let stored = page.stored().entries;
    assert_eq!(stored.len(), 1);
    let exchanges = &stored[0].entry.content().exchanges;
    assert_eq!(exchanges.len(), 1);
    assert_eq!(exchanges[0].prompt, None);
    assert_eq!(exchanges[0].response, Response::default());
    let id = stored[0].entry.id();
    assert_eq!(page.selected(), Some(id));
    let browser = page.browser();
    assert!(
        page.cx
            .update(|window, cx| browser.read(cx).row_is_focused(id, window))
    );
    page.close();
}

#[gpui::test]
fn a_new_entry_starts_in_the_filtered_role_and_language(cx: &mut TestAppContext) {
    let mut page = open(cx, "prayers-filtered", &[], &[]);
    let browser = page.browser();
    browser.update(page.cx, |browser, cx| {
        browser.choose_filter(0, Some(1), cx);
        browser.choose_filter(1, Some(0), cx);
    });

    page.name_new("Greeting");
    page.cx.simulate_keystrokes("enter");
    page.wait_toast("Created Greeting.");

    let stored = page.stored().entries;
    assert_eq!(stored[0].entry.content().language, "English");
    assert_eq!(stored[0].entry.content().role, LiturgicalRole::Greeting);
    page.close();
}

#[gpui::test]
fn search_covers_prompts_and_responses_and_keeps_the_selection(cx: &mut TestAppContext) {
    let entries = [
        ("Amen", content(Some("Through Christ our Lord."), "Amen.")),
        ("Greeting", content(None, "And with your spirit.")),
    ];
    let mut page = open(cx, "prayers-search", &entries, &[]);
    page.click("row-Amen");
    let amen = page.id_of("Amen");

    let browser = page.browser();
    page.cx.update(|window, cx| {
        let field = browser.read(cx).search_field().clone();
        field.focus(window, cx);
    });
    page.cx.simulate_input("your spirit");
    settle(page.cx);
    assert_eq!(page.names(), ["Greeting"]);
    assert_eq!(page.selected(), Some(amen));

    page.click("button-Clear");
    assert_eq!(page.names(), ["Amen", "Greeting"]);

    page.cx.update(|window, cx| {
        let field = browser.read(cx).search_field().clone();
        field.focus(window, cx);
    });
    page.cx.simulate_input("christ our");
    settle(page.cx);
    assert_eq!(page.names(), ["Amen"]);
    page.close();
}

#[gpui::test]
fn a_typed_name_is_asked_about_before_another_destination(cx: &mut TestAppContext) {
    let mut page = open(cx, "prayers-destination", &[], &[]);
    page.name_new("Dismissal");

    page.click("button-Themes");
    page.wait_dialog("Create Dismissal?");
    page.click("button-Keep typing");
    assert_eq!(page.destination(), Destination::Library);
    assert!(page.drafting());

    page.click("button-Themes");
    page.wait_dialog("Create Dismissal?");
    page.click("button-Discard");
    assert_eq!(page.destination(), Destination::Themes);
    assert!(page.stored().entries.is_empty());
    page.close();
}

#[gpui::test]
fn a_typed_name_can_be_stored_on_the_way_to_another_tab(cx: &mut TestAppContext) {
    let mut page = open(cx, "prayers-tab", &[], &[]);
    page.name_new("Dismissal");

    page.click("tab-0");
    page.wait_dialog("Create Dismissal?");
    page.click("button-Create entry");
    page.wait_toast("Created Dismissal.");

    let shell = page.shell.clone();
    wait(page.cx, |cx| {
        shell.read_with(cx, |shell, cx| shell.local_view(cx) == Some("Songs"))
    });
    assert_eq!(page.stored().entries.len(), 1);
    page.close();
}

#[gpui::test]
fn escape_and_present_ask_only_when_something_is_typed(cx: &mut TestAppContext) {
    let mut page = open(cx, "prayers-escape", &[], &[]);
    page.click("reusable-new");
    page.cx.simulate_keystrokes("escape");
    settle(page.cx);
    assert_eq!(page.dialog(), None);
    assert!(!page.drafting());

    page.name_new("Gloria");
    page.cx.simulate_keystrokes("escape");
    page.wait_dialog("Create Gloria?");
    press(page.cx, "escape");
    assert_eq!(page.dialog(), None);
    assert!(page.drafting());

    page.click("button-Present");
    page.wait_dialog("Create Gloria?");
    assert!(page.stored().entries.is_empty());
    page.close();
}

#[gpui::test]
fn archive_acts_at_once_and_is_undone(cx: &mut TestAppContext) {
    let entries = [
        ("Amen", content(None, "Amen.")),
        ("Greeting", content(None, "And with your spirit.")),
    ];
    let mut page = open(cx, "prayers-archive", &entries, &[]);
    page.click("row-Amen");

    page.choose("Amen", 1);
    page.wait_toast("Archived Amen. Mass plans that use it keep it.");
    assert_eq!(page.names(), ["Greeting"]);
    let greeting = page.id_of("Greeting");
    assert_eq!(page.selected(), Some(greeting));

    page.click("button-Undo");
    page.wait_toast("Restored Amen.");
    assert_eq!(page.names(), ["Amen", "Greeting"]);
    page.close();
}

#[gpui::test]
fn delete_permanently_names_the_entry_and_starts_on_cancel(cx: &mut TestAppContext) {
    let entries = [("Amen", content(None, "Amen."))];
    let mut page = open(cx, "prayers-delete", &entries, &["Amen"]);
    page.click("button-Show archived");
    page.click("row-Amen");

    page.choose("Amen", 2);
    page.wait_dialog("Delete Amen permanently?");
    press(page.cx, "enter");
    assert_eq!(page.dialog(), None);
    assert_eq!(page.stored().entries.len(), 1);

    page.choose("Amen", 2);
    page.wait_dialog("Delete Amen permanently?");
    page.click("button-Delete permanently");
    page.wait_toast("Deleted Amen permanently.");
    assert!(page.stored().entries.is_empty());
    page.close();
}

/// A store whose entries a Mass plan links, everything else real.
struct Linked(StorageSlot);

impl Source<Responses> for Linked {
    fn list(&self) -> StoreFuture<Listing<Responses>> {
        Source::<Responses>::list(&self.0)
    }

    fn create(&self, name: String, content: ResponseContent) -> StoreFuture<ResponseEntryId> {
        Source::<Responses>::create(&self.0, name, content)
    }

    fn rename(
        &self,
        id: ResponseEntryId,
        name: String,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        Source::<Responses>::rename(&self.0, id, name, session, expected)
    }

    fn save(
        &self,
        id: ResponseEntryId,
        content: ResponseContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        Source::<Responses>::save(&self.0, id, content, session, expected)
    }

    fn history(&self, id: ResponseEntryId) -> StoreFuture<Revisions<ResponseContent>> {
        Source::<Responses>::history(&self.0, id)
    }

    fn restore(
        &self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        Source::<Responses>::restore(&self.0, revision, expected)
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

    fn references(&self, _: ResponseEntryId) -> StoreFuture<Vec<ReferenceKind>> {
        Box::pin(async { Ok(vec![ReferenceKind::MassPlan]) })
    }
}

#[gpui::test]
fn a_linked_entry_says_why_it_cannot_be_deleted(cx: &mut TestAppContext) {
    let entries = [("Amen", content(None, "Amen."))];
    let mut page = open(cx, "prayers-linked", &entries, &["Amen"]);
    let (shell, source) = (page.shell.clone(), Rc::new(Linked(page.slot.clone())));
    page.cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_prayers_source(source, window, cx);
        });
    });
    page.wait_listed(1);
    page.click("button-Show archived");
    page.click("row-Amen");

    page.choose("Amen", 2);
    page.wait_dialog("Delete Amen permanently?");

    let description = page.shell.read_with(page.cx, |shell, cx| {
        shell.overlays().top_description(cx).map(|d| d.to_string())
    });
    assert_eq!(
        description.as_deref(),
        Some(
            "Amen (Greeting \u{b7} English) can\u{2019}t be deleted: Mass plans still link it, in a \
             current or an earlier revision. Archived, it stays out of planning."
        )
    );
    assert!(!present(page.cx, "button-Delete permanently"));
    page.close();
}

#[gpui::test]
fn a_duplicate_keeps_the_words_as_typed_under_new_identities(cx: &mut TestAppContext) {
    let words = "  Amen.\n\nAmen. ";
    let entries = [("Amen", content(Some("Let us pray."), words))];
    let mut page = open(cx, "prayers-duplicate", &entries, &[]);
    page.click("row-Amen");

    page.choose("Amen", 0);
    page.wait_dialog("Duplicate Amen");
    page.cx.simulate_keystrokes("enter");
    page.wait_toast("Created Amen (copy).");

    let stored = page.stored().entries;
    let copy = stored
        .iter()
        .find(|record| record.entry.name() == "Amen (copy)")
        .expect("the copy");
    let exchange = &copy.entry.content().exchanges[0];
    assert_eq!(exchange.response.text, words);
    assert_ne!(exchange.id, ExchangeId::from_entity(entity(1)));
    assert_eq!(page.selected(), Some(copy.entry.id()));
    page.close();
}

#[gpui::test]
fn one_of_two_identical_entries_is_told_apart_and_deleted(cx: &mut TestAppContext) {
    let entries = [
        ("Amen", content(None, "Amen.")),
        ("Amen", content(None, "Amen.")),
    ];
    let mut page = open(cx, "prayers-twins", &entries, &["Amen"]);
    page.click("button-Show archived");
    page.click("row-Amen");
    let chosen = page.selected().expect("a row is selected");
    let stored = page.stored().entries;
    let other = stored
        .iter()
        .map(|record| record.entry.id())
        .find(|id| *id != chosen)
        .expect("the other one");
    let browser = page.browser();
    let (told, twin) = browser.read_with(page.cx, |browser, _| {
        (browser.described(chosen), browser.described(other))
    });
    assert_ne!(told, twin);

    page.click(&format!("button-More actions for {told}"));
    page.click("choice-2");
    page.wait_dialog(&format!("Delete {told} permanently?"));
    page.click("button-Delete permanently");
    page.wait_toast(&format!("Deleted {told} permanently."));

    let left = page.stored().entries;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].entry.id(), other);
    page.close();
}

#[gpui::test]
fn a_duplicate_is_offered_a_name_no_entry_has(cx: &mut TestAppContext) {
    let entries = [("Amen", content(None, "Amen."))];
    let mut page = open(cx, "prayers-copies", &entries, &[]);
    for name in ["Amen (copy)", "Amen (copy 2)"] {
        page.click("row-Amen");
        page.choose("Amen", 0);
        page.wait_dialog("Duplicate Amen");
        page.cx.simulate_keystrokes("enter");
        page.wait_toast(&format!("Created {name}."));
    }
    assert_eq!(page.stored().entries.len(), 3);
    page.close();
}

#[gpui::test]
fn a_second_enter_in_duplicate_makes_no_second_copy(cx: &mut TestAppContext) {
    let entries = [("Amen", content(None, "Amen."))];
    let mut page = open(cx, "prayers-twice", &entries, &[]);
    page.click("row-Amen");
    page.choose("Amen", 0);
    page.wait_dialog("Duplicate Amen");

    let enter = gpui::Keystroke::parse("enter").expect("key");
    page.cx.update(|window, cx| {
        window.dispatch_keystroke(enter.clone(), cx);
        window.dispatch_keystroke(enter, cx);
    });
    page.wait_toast("Created Amen (copy).");

    assert_eq!(page.stored().entries.len(), 2);
    let shown = toasts(&page.shell, page.cx);
    assert!(!shown.iter().any(|toast| toast.contains("still saving")));
    page.close();
}

#[gpui::test]
fn a_new_entry_keeps_the_keyboard_while_an_archive_finishes(cx: &mut TestAppContext) {
    let entries = [("Amen", content(None, "Amen."))];
    let mut page = open(cx, "prayers-during", &entries, &[]);
    page.click("row-Amen");
    let amen = page.id_of("Amen");
    let browser = page.browser();

    page.cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.act_on(amen, Action::Archive, window, cx);
            browser.start_new(window, cx);
        });
    });
    page.wait_toast("Archived Amen. Mass plans that use it keep it.");
    page.cx.simulate_input("Gloria");
    page.cx.simulate_keystrokes("enter");
    page.wait_toast("Created Gloria.");

    page.close();
}

#[gpui::test]
fn a_closed_database_offers_no_retry_and_lists_nothing_as_empty(cx: &mut TestAppContext) {
    let store = cx
        .new(|cx| LibraryStore::unavailable("The parish database couldn\u{2019}t be opened.", cx));
    let (shell, cx) = open_store(cx, store);
    click(cx, "tab-1");
    settle(cx);

    assert!(present(cx, "reusable-unavailable"));
    assert!(!present(cx, "button-Try again"));
    assert!(!present(cx, "reusable-empty"));
    let browser = shell.read_with(cx, |shell, _| shell.prayers().clone());
    browser.read_with(cx, |browser, _| {
        assert!(matches!(browser.state(), State::Unavailable(_)));
    });
}

#[gpui::test]
fn a_response_of_several_lines_is_shown_and_listed_as_typed(cx: &mut TestAppContext) {
    let words = "Lord, hear us.\nLord, graciously hear us.\n\nAmen.";
    let entries = [
        ("Litany", content(None, words)),
        ("Short", content(None, "Amen.")),
    ];
    let mut page = open(cx, "prayers-lines", &entries, &[]);
    let browser = page.browser();
    let litany = page.id_of("Litany");
    browser.read_with(page.cx, |browser, _| {
        let entry = browser.entry(litany).expect("listed");
        assert_eq!(entry.content.exchanges[0].response.text, words);
    });

    page.click("row-Short");
    let short = page.cx.debug_bounds("reusable-exchange-1").expect("shown");
    page.click("row-Litany");
    let long = page.cx.debug_bounds("reusable-exchange-1").expect("shown");
    assert!(long.size.height > short.size.height);
    page.close();
}

#[gpui::test]
fn search_reads_curly_and_straight_marks_alike(cx: &mut TestAppContext) {
    let entries = [
        ("Lord\u{2019}s Prayer", content(None, "Our Father.")),
        ("Reply", content(None, "\"Amen\"")),
    ];
    let mut page = open(cx, "prayers-marks", &entries, &[]);
    let browser = page.browser();
    for (typed, found) in [
        ("lord's", "Lord\u{2019}s Prayer"),
        ("\u{201c}amen\u{201d}", "Reply"),
    ] {
        page.cx.update(|window, cx| {
            let field = browser.read(cx).search_field().clone();
            field.set_value(typed, window, cx);
        });
        settle(page.cx);
        assert_eq!(page.names(), [found]);
    }
    page.close();
}

fn is_restoration(entry: &storage::ResponseEntryHistoryEntry) -> bool {
    entry
        .revision
        .as_ref()
        .is_ok_and(|revision| revision.kind == RevisionKind::Restoration)
}

/// A store in which one entry can't be read, everything else real.
struct Unreadable(StorageSlot, ResponseEntryId);

impl Source<Responses> for Unreadable {
    fn list(&self) -> StoreFuture<Listing<Responses>> {
        let (listed, damaged) = (Source::<Responses>::list(&self.0), self.1);
        let history = Source::<Responses>::history(&self.0, damaged);
        Box::pin(async move {
            let mut listing = listed.await?;
            let mended = history
                .await
                .is_ok_and(|all| all.last().is_some_and(is_restoration));
            let found = listing.entries.iter().position(|entry| entry.id == damaged);
            let at = found.filter(|_| !mended);
            if let Some(at) = at {
                let entry = listing.entries.remove(at);
                listing.damaged.push(Damaged {
                    id: entry.id,
                    archived: entry.archived,
                });
            }
            Ok(listing)
        })
    }

    fn create(&self, name: String, content: ResponseContent) -> StoreFuture<ResponseEntryId> {
        Source::<Responses>::create(&self.0, name, content)
    }

    fn rename(
        &self,
        id: ResponseEntryId,
        name: String,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        Source::<Responses>::rename(&self.0, id, name, session, expected)
    }

    fn save(
        &self,
        id: ResponseEntryId,
        content: ResponseContent,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        Source::<Responses>::save(&self.0, id, content, session, expected)
    }

    fn history(&self, id: ResponseEntryId) -> StoreFuture<Revisions<ResponseContent>> {
        let read = Source::<Responses>::history(&self.0, id);
        let damaged = id == self.1;
        Box::pin(async move {
            let mut all = read.await?;
            if let Some(head) = all.last_mut().filter(|_| damaged)
                && !is_restoration(head)
            {
                head.revision = Err(StorageError::RevisionIntegrity { id: head.id });
            }
            Ok(all)
        })
    }

    fn restore(
        &self,
        revision: RevisionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<ResponseContent>> {
        Source::<Responses>::restore(&self.0, revision, expected)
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
fn an_unreadable_entry_is_archived_restored_and_deleted(cx: &mut TestAppContext) {
    let entries = [("Amen", content(None, "Amen."))];
    let mut page = open(cx, "prayers-damaged", &entries, &[]);
    let id = page.id_of("Amen");
    let (shell, source) = (
        page.shell.clone(),
        Rc::new(Unreadable(page.slot.clone(), id)),
    );
    page.cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.set_prayers_source(source, window, cx);
        });
    });
    page.wait_listed(0);
    page.click("button-Show archived");
    page.click("row-This entry can\u{2019}t be read");

    page.click("button-Archive");
    let short = id.to_string()[..8].to_owned();
    page.wait_toast(&format!(
        "Archived unreadable entry {short}. Mass plans that use it keep it."
    ));
    page.click("button-Restore");
    page.wait_toast(&format!("Restored unreadable entry {short}."));
    page.click("button-Archive");
    let browser = page.browser();
    wait(page.cx, |cx| {
        browser.read_with(cx, |browser, _| browser.listing().damaged[0].archived)
    });
    settle(page.cx);
    page.click("button-Delete permanently");
    page.wait_dialog(&format!("Delete unreadable entry {short} permanently?"));
    page.click("button-Delete permanently");
    page.wait_toast(&format!("Deleted unreadable entry {short} permanently."));

    assert!(page.stored().entries.is_empty());
    page.close();
}

#[gpui::test]
fn quit_asks_about_a_typed_name_first(cx: &mut TestAppContext) {
    let mut page = open(cx, "prayers-quit", &[], &[]);
    page.name_new("Gloria");
    let shell = page.shell.clone();
    let allowed = shell.update_in(page.cx, |shell, window, cx| shell.allow_close(window, cx));
    assert!(!allowed);
    settle(page.cx);

    page.click("button-Quit");
    page.wait_dialog("Create Gloria?");
    // Nothing may settle after this, because the window closes.
    click(page.cx, "button-Discard");

    assert!(shell.read_with(page.cx, |shell, _| shell.quit_confirmed()));
    assert!(page.stored().entries.is_empty());
    page.close();
}

#[gpui::test]
fn recovery_does_not_wait_on_a_typed_name(cx: &mut TestAppContext) {
    let mut page = open(cx, "prayers-recovery", &[], &[]);
    use_projector(&page.shell, page.cx);
    page.name_new("Gloria");

    let shell = page.shell.clone();
    shell.update_in(page.cx, |shell, window, cx| {
        shell.finish_startup_recovery(interrupted_session(), window, cx);
    });
    settle(page.cx);

    assert!(shell.read_with(page.cx, |shell, _| shell.presenter_mode().is_presenter()));
    assert_eq!(page.dialog(), None);
    assert!(page.drafting());
    page.click("header-exit-presenter");
    if present(page.cx, "button-End presentation") {
        page.click("button-End presentation");
    }
    page.close();
}

#[gpui::test]
fn a_long_row_is_whole_at_1366_by_768_and_200_percent(cx: &mut TestAppContext) {
    let mut long = content(None, "");
    long.role = LiturgicalRole::MemorialAcclamation;
    long.language = "Cebuano".to_owned();
    let entries = [("Sanctus", long)];
    let mut page = open(cx, "prayers-large", &entries, &["Sanctus"]);
    let browser = page.browser();
    browser.update(page.cx, |browser, cx| browser.set_show_archived(true, cx));
    page.cx.simulate_resize(size(px(1366.0), px(768.0)));
    let shell = page.shell.clone();
    shell.update(page.cx, |shell, cx| {
        shell.change_from_settings(EnvironmentChange::SetScale(InterfaceScale::Percent200), cx);
    });
    settle(page.cx);

    let row = page.cx.debug_bounds("row-Sanctus").expect("row");
    let detail = page.cx.debug_bounds("detail-Sanctus").expect("detail");
    let badges = page.cx.debug_bounds("badges-Sanctus").expect("badges");
    assert!(
        badges.top() >= detail.bottom(),
        "badges have their own line"
    );
    for part in [detail, badges] {
        assert!(part.left() >= row.left() && part.right() <= row.right());
        assert!(part.bottom() <= row.bottom());
    }
    page.close();
}
