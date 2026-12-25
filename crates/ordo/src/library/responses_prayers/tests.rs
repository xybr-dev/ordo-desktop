//! Behaviour of Library → Responses & Prayers through the shell that hosts it,
//! over a real parish store.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use domain::{
    identity::{ExchangeId, ResponseEntryId},
    private_text::PrivateText,
    projected_header::HeaderChoice,
    reusable_content::{
        Exchange, LiturgicalRole, Prompt, PromptSpeaker, ReferenceKind, Response, ResponseContent,
        ResponseSpeaker,
    },
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use storage::{ResponseEntryContent, ResponseEntryList};

use super::{Responses, ResponsesBrowser};
use crate::{
    library::browser::{Listing, Source},
    shell::{ShellView, rail::Destination},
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
