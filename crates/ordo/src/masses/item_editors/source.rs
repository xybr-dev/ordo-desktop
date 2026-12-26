//! Where a response or General Presentation item takes its content from: the
//! Library entry it follows, its own changed copy of one, or words written for
//! this Mass only. Nothing is ever merged, and the Library is never written.

use std::collections::HashMap;

use domain::{
    identity::{MassItemId, MassPlanId, RevisionId},
    mass_planning::{
        EntryRevisions, ItemContent, LinkedEntry, LocalContent, MassPlanError, MassPlans,
        OnLocalContent, PlanItem,
    },
    projected_header::HeaderChoice,
    reusable_content::{Exchange, LiturgicalRole, PresentationContent, Response, ResponseContent},
    song_library::match_key,
};
use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, ParentElement, SharedString, Styled,
    Subscription, Task, Window, div, prelude::*, rgb,
};
use ui::{
    overlay::Overlay,
    primitives::field::{FieldEvent, FieldState},
};

use super::{Part, Planner, Slot};
use crate::{
    library::general_presentations::{editor::Slot as SlideText, text_slide},
    masses::{
        editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
        index::{LibraryPlace, store::Entries},
    },
    songs::{
        search_box::{Choose, Reveal, SearchBox, search_box},
        store::fresh_entity,
    },
    three_panes::{Look, PaneOwner as _},
};

/// Enough entries to choose from without pushing the item's content far down.
const PICKER_ROWS: usize = 8;

/// What the question says goes from a response or General Presentation.
const WORDS_GO: &str =
    "What was changed or written for this Mass in this item is dropped. Undo brings it back.";

/// The operator asked to see what `item` presents in the Library.
pub(in crate::masses) struct OpenInLibrary {
    pub place: LibraryPlace,
    pub item: MassItemId,
}

impl EventEmitter<OpenInLibrary> for Planner {}

/// One entry of the Library.
pub(super) struct Listed {
    entry: LinkedEntry,
    /// The match key of its name, for the search and the order of the list.
    key: String,
    /// Its name, current revision and content; `None` when it can't be read.
    readable: Option<(String, RevisionId, LocalContent)>,
    archived: bool,
}

/// An entry's current revision, when it can be read, and whether it is archived.
type Standing = (Option<RevisionId>, bool);

/// An entry the picker offers: its name, and its language if it has one.
type Offered = (LinkedEntry, String, Option<String>);

/// The entry picker that is up.
struct Picking {
    item: MassItemId,
    field: FieldState,
    /// The button that opened it, which takes the keyboard back.
    opener: Option<FocusHandle>,
    rows: Vec<Offered>,
    active: usize,
    /// Set by a key that moved the active row, so it is scrolled into view.
    reveal: bool,
    _typed: Subscription,
}

/// A revision that is no longer its entry's current one.
struct Earlier {
    /// `None` while being read.
    read: Option<Result<LocalContent, ()>>,
    _reading: Task<()>,
}

/// What the pane has read of the Library, and the picker over it.
#[derive(Default)]
pub(super) struct Shelf {
    /// `None` until read.
    listed: Option<Result<Vec<Listed>, ()>>,
    earlier: HashMap<RevisionId, Earlier>,
    reading: Option<Task<()>>,
    picking: Option<Picking>,
}

/// Where a response or General Presentation item takes its content from:
/// nowhere yet, an entry, its own copy of one, or words of its own.
#[derive(Default)]
pub(super) struct Source {
    pub entry: Option<LinkedEntry>,
    /// The revision its copy of the entry was made from.
    pub base: Option<RevisionId>,
    /// What it holds itself.
    pub content: Option<LocalContent>,
}

impl Source {
    /// `None` for a kind of item that takes no entry.
    pub(super) fn of(item: &PlanItem) -> Option<Self> {
        let content = match item.content() {
            ItemContent::Response { source, .. } => {
                source.content().cloned().map(LocalContent::Response)
            }
            ItemContent::GeneralPresentation { source, .. } => {
                source.content().cloned().map(LocalContent::Presentation)
            }
            _ => return None,
        };
        Some(Self {
            entry: item.linked_entry(),
            base: item.local().map(|copy| copy.base),
            content,
        })
    }

    /// The content the item holds itself, and whether it is for this Mass
    /// only rather than a copy.
    pub(super) fn held(&self) -> Option<(&LocalContent, bool)> {
        let content = self.content.as_ref()?;
        Some((content, self.entry.is_none()))
    }
}

/// The operation that stores `content` in an item that holds its own.
pub(super) fn put(
    id: MassItemId,
    own: bool,
    content: LocalContent,
) -> impl FnOnce(&mut MassPlans, MassPlanId, RevisionId) -> Result<(), MassPlanError> + use<> {
    move |plans: &mut MassPlans, plan, next| {
        if own {
            plans.set_own_content(plan, next, id, content)
        } else {
            plans.edit_local(plan, next, id, content)
        }
    }
}

/// Whether anything was written in content made for this Mass only.
fn has_words(content: &LocalContent) -> bool {
    match content {
        LocalContent::Response(content) => content
            .exchanges
            .iter()
            .any(|held| held.prompt.is_some() || !held.response.text.trim().is_empty()),
        LocalContent::Presentation(content) => content.slides.iter().any(|slide| {
            let blank = domain::reusable_content::SlideContent::Text {
                header: None,
                body: String::new(),
                footer: None,
            };
            slide.content != blank
        }),
    }
}

/// What a new content for this Mass only starts with: one empty exchange or
/// Slide to type in.
fn blank(content: &ItemContent, language: &str) -> Option<LocalContent> {
    match content {
        ItemContent::Response { .. } => Some(LocalContent::Response(ResponseContent {
            role: LiturgicalRole::Other,
            language: language.to_owned(),
            header: HeaderChoice::Inherit,
            exchanges: vec![Exchange {
                id: domain::identity::ExchangeId::from_entity(fresh_entity()),
                prompt: None,
                response: Response::default(),
            }],
        })),
        ItemContent::GeneralPresentation { .. } => {
            Some(LocalContent::Presentation(PresentationContent {
                slides: vec![text_slide()],
                ..PresentationContent::default()
            }))
        }
        _ => None,
    }
}

/// The text to type in first in new content.
fn first_text(id: MassItemId, written: &LocalContent) -> Option<Slot> {
    match written {
        LocalContent::Response(written) => {
            let exchange = written.exchanges.first()?.id;
            Some(Slot::Exchange(id, exchange, Part::Prompt))
        }
        LocalContent::Presentation(written) => {
            let slide = written.slides.first()?.id;
            Some(Slot::Slide(id, SlideText::Body(slide)))
        }
    }
}

fn listed((responses, presentations): Entries) -> Vec<Listed> {
    let mut listed = Vec::new();
    listed.extend(responses.entries.iter().map(|record| {
        let entry = &record.entry;
        Listed {
            entry: LinkedEntry::Response(entry.id()),
            key: match_key(entry.name()),
            readable: Some((
                entry.name().to_owned(),
                entry.revision(),
                LocalContent::Response(entry.content().clone()),
            )),
            archived: record.archived_at.is_some(),
        }
    }));
    listed.extend(presentations.entries.iter().map(|record| {
        let entry = &record.entry;
        Listed {
            entry: LinkedEntry::Presentation(entry.id()),
            key: match_key(entry.name()),
            readable: Some((
                entry.name().to_owned(),
                entry.revision(),
                LocalContent::Presentation(entry.content().clone()),
            )),
            archived: record.archived_at.is_some(),
        }
    }));
    let damaged = responses
        .damaged
        .iter()
        .map(|entry| (LinkedEntry::Response(entry.id), entry.is_archived));
    let damaged = damaged.chain(
        presentations
            .damaged
            .iter()
            .map(|entry| (LinkedEntry::Presentation(entry.id), entry.is_archived)),
    );
    listed.extend(damaged.map(|(entry, archived)| Listed {
        entry,
        key: String::new(),
        readable: None,
        archived,
    }));
    listed.sort_by(|one, other| one.key.cmp(&other.key));
    listed
}

impl Shelf {
    /// Takes the picker down and forgets the reads that failed, as when
    /// another item is selected.
    pub(super) fn close(&mut self) {
        self.picking = None;
        self.forget_failures();
    }

    /// So that a read that failed is asked for again.
    fn forget_failures(&mut self) {
        self.earlier
            .retain(|_, held| !matches!(held.read, Some(Err(()))));
    }

    fn all(&self) -> &[Listed] {
        match &self.listed {
            Some(Ok(listed)) => listed,
            _ => &[],
        }
    }

    fn find(&self, entry: LinkedEntry) -> Option<&Listed> {
        self.all().iter().find(|held| held.entry == entry)
    }

    /// The current revision of `entry`, if it can be read, and whether it is
    /// archived; `Ok(None)` when it is gone, `Err` when the Library can't be
    /// read, `None` until it is.
    pub(super) fn state_of(&self, entry: LinkedEntry) -> Option<Result<Option<Standing>, ()>> {
        if self.listed.as_ref()?.is_err() {
            return Some(Err(()));
        }
        let standing = |held: &Listed| {
            let readable = held.readable.as_ref();
            (readable.map(|(_, revision, _)| *revision), held.archived)
        };
        Some(Ok(self.find(entry).map(standing)))
    }

    /// What `entry` holds now, when it can be read.
    pub(super) fn current(&self, entry: LinkedEntry) -> Option<&LocalContent> {
        let (_, _, content) = self.find(entry)?.readable.as_ref()?;
        Some(content)
    }

    /// The current revision of every entry that can be read.
    fn latest(&self) -> EntryRevisions {
        let readable = self.all().iter().filter_map(|held| {
            let (_, revision, _) = held.readable.as_ref()?;
            Some((held.entry, *revision))
        });
        readable.collect()
    }

    /// The first entries of the kind of `content` that can be chosen for a
    /// Mass in `language` and match `typed`: those in that language first,
    /// then by name.
    fn offered(&self, content: &ItemContent, language: &str, typed: &str) -> Vec<Offered> {
        let typed = match_key(typed);
        let matching = self.all().iter().filter_map(|held| {
            let (name, _, stored) = held.readable.as_ref()?;
            let spoken = match (content, stored) {
                (ItemContent::Response { .. }, LocalContent::Response(stored)) => {
                    Some(&stored.language)
                }
                (ItemContent::GeneralPresentation { .. }, LocalContent::Presentation(_)) => None,
                _ => return None,
            };
            let matches = !held.archived && held.key.contains(&typed);
            matches.then_some((held.entry, name, spoken))
        });
        let other = |spoken: Option<&String>| spoken.is_some_and(|spoken| spoken != language);
        let first = matching.clone().filter(|(.., spoken)| !other(*spoken));
        let rest = matching.filter(|(.., spoken)| other(*spoken));
        let offered = first.chain(rest).take(PICKER_ROWS);
        offered
            .map(|(entry, name, spoken)| (entry, name.clone(), spoken.cloned()))
            .collect()
    }
}

impl Planner {
    /// Reads the Library's entries the first time they are needed.
    fn read_shelf(&mut self, cx: &mut Context<Self>) {
        let shelf = &self.editors.shelf;
        if shelf.listed.is_some() || shelf.reading.is_some() {
            return;
        }
        let asked = self.store().read(cx).entries();
        self.editors.shelf.reading = Some(cx.spawn(async move |planner, cx| {
            // Keyed and sorted once, off the GPUI thread.
            let read = match asked.await {
                Ok(entries) => Ok(cx
                    .background_executor()
                    .spawn(async move { listed(entries) })
                    .await),
                Err(error) => Err(error),
            };
            let _ = planner.update(cx, |planner, cx| {
                let shelf = &mut planner.editors.shelf;
                shelf.reading = None;
                shelf.listed = Some(read.map_err(|error| {
                    eprintln!("the Library's entries could not be read: {error}");
                }));
                planner.offer(cx);
                cx.notify();
            });
        }));
    }

    /// What `entry` held at `revision`; `None` while it is being read.
    fn at_revision(
        &mut self,
        entry: LinkedEntry,
        revision: RevisionId,
        cx: &mut Context<Self>,
    ) -> Option<Result<LocalContent, ()>> {
        let current = self.editors.shelf.find(entry)?.readable.as_ref();
        if let Some((_, _, content)) = current.filter(|(_, at, _)| *at == revision) {
            return Some(Ok(content.clone()));
        }
        if let Some(held) = self.editors.shelf.earlier.get(&revision) {
            return held.read.clone();
        }
        let asked = self.store().read(cx).revision(entry, revision);
        let reading = cx.spawn(async move |planner, cx| {
            let read = asked.await.map_err(|error| {
                eprintln!("an entry's revision could not be read: {error}");
            });
            let _ = planner.update(cx, |planner, cx| {
                if let Some(held) = planner.editors.shelf.earlier.get_mut(&revision) {
                    held.read = Some(read);
                    cx.notify();
                }
            });
        });
        let held = Earlier {
            read: None,
            _reading: reading,
        };
        self.editors.shelf.earlier.insert(revision, held);
        None
    }

    /// What an item that follows `entry` shows: the bound revision, or else
    /// the current one. `None` while it is being read.
    fn followed(
        &mut self,
        entry: LinkedEntry,
        cx: &mut Context<Self>,
    ) -> Option<Result<LocalContent, ()>> {
        let current = self.editors.shelf.find(entry);
        let current = current.and_then(|held| held.readable.as_ref());
        let current = current.map(|(_, revision, _)| *revision);
        let revision = self.bound(entry, cx).or(current)?;
        self.at_revision(entry, revision, cx)
    }

    fn source_of(&self, id: MassItemId, cx: &App) -> Option<Source> {
        let content = self.draft().session.read(cx).content();
        Source::of(content.sections.item(id)?)
    }

    pub(super) fn bound(&self, entry: LinkedEntry, cx: &App) -> Option<RevisionId> {
        let content = self.draft().session.read(cx).content();
        content.bindings.get(&entry).copied()
    }

    /// The source of `item`, what can be done about it, and the content to
    /// show below, when there is one.
    pub(super) fn source_part(
        &mut self,
        id: MassItemId,
        item: &PlanItem,
        look: Look,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<LocalContent>) {
        self.read_shelf(cx);
        let source = Source::of(item).unwrap_or_default();
        let entry = source.entry;
        // Also for a copy, to compare it with before it is dropped.
        let followed = entry.and_then(|entry| self.followed(entry, cx));
        let held = entry.and_then(|entry| self.editors.shelf.find(entry));
        let readable = held.and_then(|held| held.readable.as_ref());
        let current = readable.map(|(_, revision, _)| *revision);
        let name = readable.map_or("entry", |(name, _, _)| name.as_str());
        let heading = match (entry, &source.content) {
            (None, None) => "Nothing chosen yet.".to_owned(),
            (Some(_), None) => format!("From the Library: {name}"),
            (Some(_), Some(_)) => {
                format!("Changed for this Mass, from the Library\u{2019}s {name}")
            }
            (None, Some(_)) => "Written for this Mass only.".to_owned(),
        };
        let mut notes: Vec<&'static str> = Vec::new();
        match (&self.editors.shelf.listed, held) {
            (None, _) if entry.is_some() => notes.push("Reading the Library\u{2026}"),
            (Some(Err(())), _) => notes.push("The Library couldn\u{2019}t be read."),
            (Some(Ok(_)), None) if entry.is_some() => notes.push(
                "That entry is no longer in the Library. It stays chosen until you change it.",
            ),
            (_, Some(held)) if held.readable.is_none() => notes.push(
                "The Library\u{2019}s entry can\u{2019}t be read. It stays chosen until you \
                 change it.",
            ),
            _ => {}
        }
        if held.is_some_and(|held| held.archived) {
            notes.push("It is archived in the Library and still works here.");
        }
        let linked = entry.is_some() && source.content.is_none();
        let bound = entry.and_then(|entry| self.bound(entry, cx));
        let newer = linked && current.is_some() && current != bound;
        if newer {
            notes.push(
                "The Library has a newer version. This Mass shows the earlier one until you \
                 take it, for every item that follows the entry.",
            );
        } else if source.base.is_some() && current.is_some() && current != source.base {
            notes.push("The Library\u{2019}s entry changed after this copy was made.");
        }
        let unread = linked && matches!(followed, Some(Err(())));
        if unread && current.is_some() {
            notes.push("The version this Mass uses can\u{2019}t be read.");
        }
        let content = match &source.content {
            Some(content) => Some(content.clone()),
            None => followed.and_then(Result::ok),
        };
        let mut part = look.stack().child(look.label("Source")).child(
            look.strong(heading.clone())
                .debug_selector(move || format!("source-{heading}")),
        );
        part = part.children(notes.into_iter().map(|note| {
            look.meta(note)
                .debug_selector(move || format!("source-note-{note}"))
                .text_color(rgb(look.palette.warning))
        }));
        let standing = (content.is_some(), newer, unread);
        let actions = self.source_actions(id, &source, standing, look, cx);
        part = part.child(
            div()
                .flex()
                .flex_wrap()
                .gap(look.size(ui::tokens::spacing::RELATED))
                .children(actions),
        );
        let picking = self.editors.shelf.picking.as_ref();
        if picking.is_some_and(|picking| picking.item == id) && self.editable() {
            part = part.child(self.picker_box(id, item, look, cx));
        }
        (part.into_any_element(), content)
    }

    /// The buttons under the source. `shown`, `newer` and `unread` say
    /// whether the content is on screen, the Library has a newer one and the
    /// one in use can't be read.
    fn source_actions(
        &mut self,
        id: MassItemId,
        source: &Source,
        (shown, newer, unread): (bool, bool, bool),
        look: Look,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        type Press = fn(&mut Planner, MassItemId, &mut Window, &mut Context<Planner>);
        let found = source
            .entry
            .and_then(|entry| self.editors.shelf.find(entry));
        let listed = found.is_some();
        // Without either there is no version to return to.
        let returnable = found.is_some_and(|held| held.readable.is_some())
            || source
                .entry
                .and_then(|entry| self.bound(entry, cx))
                .is_some();
        let editable = self.editable();
        let unset = source.entry.is_none() && source.content.is_none();
        let linked = source.entry.is_some() && source.content.is_none();
        let retry = unread || matches!(self.editors.shelf.listed, Some(Err(())));
        let offers: [(bool, &'static str, &'static str, Press); 8] = [
            (retry, "source-retry", "Try again", Self::read_again),
            (
                editable && unset,
                "source-choose",
                "Choose from the Library",
                Self::open_picker,
            ),
            (
                editable && unset,
                "source-write",
                "Write for this Mass only",
                Self::write_own,
            ),
            (
                editable && !unset,
                "source-change",
                "Change",
                Self::open_picker,
            ),
            (
                editable && linked && shown,
                "source-customize",
                "Customize for this Mass",
                Self::customize,
            ),
            (
                editable && newer,
                "source-update",
                "Use the Library\u{2019}s newer version",
                Self::take_newer,
            ),
            (
                editable && source.base.is_some() && returnable,
                "source-return",
                "Return to the Library\u{2019}s version",
                Self::return_to_library,
            ),
            (
                listed,
                "source-open",
                "Open in Library",
                Self::open_in_library,
            ),
        ];
        let wanted = offers.into_iter().filter(|offer| offer.0);
        wanted
            .map(|(_, key, label, press)| {
                let press =
                    move |planner: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        press(planner, id, window, cx);
                    };
                self.action(key, label, look, press, cx)
            })
            .collect()
    }

    fn read_again(&mut self, _: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        self.editors.shelf.listed = None;
        self.editors.shelf.forget_failures();
        cx.notify();
    }

    fn open_in_library(&mut self, id: MassItemId, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.source_of(id, cx).and_then(|source| source.entry) {
            let place = LibraryPlace::Entry(entry);
            cx.emit(OpenInLibrary { place, item: id });
        }
    }

    fn open_picker(&mut self, id: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        let opener = window.focused(cx);
        let field = FieldState::new(window, cx);
        let planner = cx.weak_entity();
        let typed = field.subscribe(cx, move |event, cx| {
            if event == FieldEvent::Changed {
                let _ = planner.update(cx, |planner, cx| {
                    planner.offer(cx);
                    cx.notify();
                });
            }
        });
        field.focus(window, cx);
        self.editors.shelf.picking = Some(Picking {
            item: id,
            field,
            opener,
            rows: Vec::new(),
            active: 0,
            reveal: false,
            _typed: typed,
        });
        self.offer(cx);
        cx.notify();
    }

    /// Lists what the picker offers now, from the first row.
    fn offer(&mut self, cx: &App) {
        let Some(picking) = &self.editors.shelf.picking else {
            return;
        };
        let content = self.draft().session.read(cx).content();
        let Some(item) = content.sections.item(picking.item) else {
            return;
        };
        let typed = picking.field.value(cx);
        let shelf = &self.editors.shelf;
        let offered = shelf.offered(item.content(), &content.language, &typed);
        if let Some(picking) = &mut self.editors.shelf.picking {
            (picking.rows, picking.active) = (offered, 0);
        }
    }

    /// **Escape** or **Done**: the keyboard goes back to the button that
    /// opened the search.
    fn dismiss_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picking) = self.editors.shelf.picking.take() else {
            return;
        };
        let home = self.panes().middle_focus();
        let back = picking.opener.unwrap_or_else(|| home.clone());
        window.focus(&back, cx);
        cx.notify();
    }

    fn picker_box(
        &mut self,
        id: MassItemId,
        item: &PlanItem,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let moved = self.editors.shelf.picking.as_mut();
        let moved = moved.is_some_and(|picking| std::mem::take(&mut picking.reveal));
        let reveal = moved.then(|| Box::new(self.panes().middle_reveal()) as Reveal);
        let Some(picking) = &self.editors.shelf.picking else {
            return div().into_any_element();
        };
        let rows = picking
            .rows
            .iter()
            .map(|(_, name, language)| (name.clone(), language.clone()))
            .collect::<Vec<_>>();
        let presentation = matches!(item.content(), ItemContent::GeneralPresentation { .. });
        let name = if presentation {
            "General Presentation"
        } else {
            "Response or prayer"
        };
        let none = match &self.editors.shelf.listed {
            None => "Reading the Library\u{2026}",
            Some(Err(())) => "The Library couldn\u{2019}t be read.",
            Some(Ok(_)) => "Nothing in the Library matches.",
        };
        let weak = cx.weak_entity();
        let choose: Choose = std::rc::Rc::new(move |at, window: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |planner, cx| planner.pick(id, at, window, cx));
        });
        let weak = cx.weak_entity();
        let spec = SearchBox {
            selector: "source-picker",
            prefix: "source-pick",
            row_id: "source-pick-row",
            done_id: "source-pick-done",
            field_id: "source-search",
            name,
            placeholder: "Search by name",
            field: &picking.field,
            active: picking.active,
            rows,
            reveal,
            none: Some(none.to_owned()),
            foot: "Archived entries aren\u{2019}t offered. Search to find more.",
        };
        let search = search_box(spec, look.environment, choose, move |window, cx| {
            let _ = weak.update(cx, |planner, cx| planner.dismiss_picker(window, cx));
        });
        // No key binding reaches a pane with Escape, so it is heard here.
        let keys = div()
            .w_full()
            .on_key_down(
                cx.listener(move |planner, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let Some(picking) = &mut planner.editors.shelf.picking else {
                        return;
                    };
                    let (active, count) = (picking.active, picking.rows.len());
                    match event.keystroke.key.as_str() {
                        "escape" => planner.dismiss_picker(window, cx),
                        "enter" if picking.field.focus_handle(cx).is_focused(window) => {
                            planner.pick(id, active, window, cx);
                        }
                        "down" if count > 0 => {
                            (picking.active, picking.reveal) = ((active + 1) % count, true);
                        }
                        "up" if count > 0 => {
                            (picking.active, picking.reveal) = ((active + count - 1) % count, true);
                        }
                        _ => return,
                    }
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(search);
        self.part("source-picking", look, keys, cx)
    }

    /// Asks before `apply` when it would drop words written for this Mass.
    /// `goes` says what, and is `None` when nothing would.
    pub(super) fn unless_words_go(
        &mut self,
        goes: Option<SharedString>,
        apply: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(goes) = goes else {
            apply(self, window, cx);
            return;
        };
        let planner = cx.weak_entity();
        let dialog = Overlay::dialog("Discard this Mass\u{2019}s words?")
            .description(goes)
            .primary("Discard and continue", move |window, cx| {
                let _ = planner.update(cx, |planner, cx| apply(planner, window, cx));
            })
            .secondary("Keep them", |_, _| {});
        self.overlays().clone().open(dialog, window, cx);
    }

    /// Takes the entry at `at` of the picker.
    fn pick(&mut self, id: MassItemId, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let picking = self.editors.shelf.picking.as_ref();
        let Some(&(entry, ..)) = picking.and_then(|picking| picking.rows.get(at)) else {
            return;
        };
        self.editors.shelf.picking = None;
        window.focus(&self.panes().middle_focus().clone(), cx);
        cx.notify();
        let Some(source) = self.source_of(id, cx) else {
            return;
        };
        let words_go = match (source.entry, &source.content) {
            (None, Some(content)) => has_words(content),
            (Some(_), Some(copy)) => {
                let shown = self.followed(entry, cx).and_then(Result::ok);
                shown.as_ref() != Some(copy)
            }
            (_, None) => false,
        };
        let latest = self.editors.shelf.latest();
        let apply = move |planner: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let latest = latest.clone();
            // What would be dropped has been asked about.
            let local = OnLocalContent::Discard;
            planner.act(
                move |plans, plan, next| plans.link_entry(plan, next, id, entry, local, &latest),
                cx,
            );
        };
        let goes = words_go.then(|| WORDS_GO.into());
        self.unless_words_go(goes, apply, window, cx);
    }

    fn write_own(&mut self, id: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.draft().session.read(cx).content();
        let found = content.sections.item(id);
        let Some(written) = found.and_then(|item| blank(item.content(), &content.language)) else {
            return;
        };
        let first = first_text(id, &written);
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        if self.act(put(id, true, written), cx) {
            self.editors.focus_next = first;
        }
    }

    fn customize(&mut self, id: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.source_of(id, cx).and_then(|source| source.entry) else {
            return;
        };
        let Some(shown) = self.bound(entry, cx) else {
            return;
        };
        let Some(Ok(content)) = self.at_revision(entry, shown, cx) else {
            return;
        };
        window.focus(&self.panes().middle_focus().clone(), cx);
        self.act(
            move |plans, plan, next| plans.customize(plan, next, id, shown, content),
            cx,
        );
    }

    fn take_newer(&mut self, id: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.source_of(id, cx).and_then(|source| source.entry) else {
            return;
        };
        let Some(&to) = self.editors.shelf.latest().get(&entry) else {
            return;
        };
        window.focus(&self.panes().middle_focus().clone(), cx);
        self.act(
            move |plans, plan, next| plans.update_link(plan, next, entry, to),
            cx,
        );
    }

    fn return_to_library(&mut self, id: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.source_of(id, cx) else {
            return;
        };
        let (Some(entry), Some(copy)) = (source.entry, source.content) else {
            return;
        };
        let latest = self.editors.shelf.latest();
        // What the item shows afterwards.
        let shown = self.followed(entry, cx).and_then(Result::ok);
        let words_go = shown.as_ref() != Some(&copy);
        window.focus(&self.panes().middle_focus().clone(), cx);
        let apply = move |planner: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let latest = latest.clone();
            let operation = move |plans: &mut MassPlans, plan, next| {
                plans.return_to_library(plan, next, id, &latest)
            };
            let Some(next) = planner.after(operation, cx) else {
                return;
            };
            let done = "Returned to the Library\u{2019}s version.";
            planner.commit_undoably(next, done.into(), None, RETRY_BEFORE_CHOICE, cx);
        };
        let goes = words_go.then(|| WORDS_GO.into());
        self.unless_words_go(goes, apply, window, cx);
    }
}
