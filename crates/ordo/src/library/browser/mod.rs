//! The browser both reusable views share: the list, search and filters, the
//! selected entry, one write at a time and the new entry being named.
//!
//! What an entry holds is its kind's ([`EntryKind`]); where it is kept is the
//! kind's [`Source`]. A new entry is stored only once it is named, and typed
//! text is asked about before it is left.

mod dialogs;
mod editing;
mod history;
mod view;

use std::{cell::Cell, collections::HashMap, hash::Hash, rc::Rc};

use domain::{
    identity::{HistorySessionId, ManagedAssetId, PresentationSlideId, RevisionId, Timestamp},
    reusable_content::{ReferenceKind, ReusableContentError},
    song_library::search_key,
};
use gpui::{
    App, Context, Entity, FocusHandle, SharedString, Subscription, Task, WeakEntity, Window, point,
    px,
};
use storage::{
    AssetUpload, EntryLinked, NamedContent, PlanningHistoryEntry, RecordKind, StorageError,
};
use time::OffsetDateTime;
use ui::{
    overlay::{OverlayHost, Toast},
    primitives::{
        field::FieldState,
        selection::{Choice, SelectionState},
    },
    scroll::Scroll,
};

pub(crate) use editing::Pane;

use crate::{
    edit_session::Edited,
    history::time::{clock, day_in_a_line, local_offset},
    library::saving::{Head, Saving},
    masses::templates::Then,
    songs::{
        LibraryState, LibraryStore,
        import_review::{FilePicker, SystemPicker},
    },
    themes::runtime::StoreFuture,
};

/// The refusal while another write is in flight.
const BUSY: &str = "Ordo is still saving the last change.";

/// One selector above the list.
pub(crate) struct Filter {
    pub label: &'static str,
    /// The choice that filters nothing.
    pub all: &'static str,
    pub options: Vec<&'static str>,
}

/// What one kind of entry is, as the browser needs it.
pub(crate) trait EntryKind: Sized + 'static {
    type Id: Copy + Eq + Hash + std::fmt::Display + 'static;
    type Content: Clone + Eq + Send + 'static;
    /// What edits the content in the detail pane.
    type Editor: Pane;
    /// What an entry's editor and its writes share besides the saving.
    type Desk: Clone + 'static;

    /// The view's name.
    const TITLE: &'static str;
    /// One entry, as a heading names it.
    const NOUN: &'static str;
    const EMPTY_TITLE: &'static str;
    const SEARCH_HINT: &'static str;

    fn filters() -> Vec<Filter>;

    /// Whether the content passes the `option` of filter `filter`.
    fn passes(content: &Self::Content, filter: usize, option: usize) -> bool;

    /// What tells two entries of one name apart.
    fn meta(content: &Self::Content) -> String;

    /// The texts of the content that search looks through, besides the name.
    fn words(content: &Self::Content) -> Vec<&str>;

    fn is_incomplete(content: &Self::Content) -> bool;

    /// What one saved change was, in a few words, for its History row.
    fn summary(
        before: &NamedContent<Self::Content>,
        after: &NamedContent<Self::Content>,
    ) -> &'static str;

    /// What differs between a version and the current state, in words.
    fn differences(
        version: &NamedContent<Self::Content>,
        current: &NamedContent<Self::Content>,
    ) -> Vec<String>;

    /// What a new entry starts with, given each filter's chosen option.
    fn blank(chosen: &[Option<usize>]) -> Self::Content;

    /// The content of a duplicate, with identities of its own.
    fn copy_of(content: &Self::Content) -> Self::Content;

    /// What the History session of an edit is kept under.
    fn edited(id: Self::Id) -> Edited;

    /// The desk of one visit to an entry.
    fn desk(source: Rc<dyn Source<Self>>, picker: Rc<dyn FilePicker>) -> Self::Desk;

    /// One write of edited content over `expected`.
    fn save(
        source: &dyn Source<Self>,
        _: &Self::Desk,
        id: Self::Id,
        content: Self::Content,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<Self::Content>> {
        source.save(id, content, session, expected)
    }

    /// The editor of one entry. `locked` is an archived one, inspect only.
    fn editor(
        saving: Saving<Self::Content>,
        desk: Self::Desk,
        locked: bool,
        overlays: OverlayHost,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self::Editor>;
}

/// A readable entry as last listed.
pub(crate) struct Entry<K: EntryKind> {
    pub id: K::Id,
    pub name: String,
    pub content: K::Content,
    pub archived: bool,
    pub revision: RevisionId,
    /// When the entry was last changed.
    pub edited_at: Timestamp,
    /// What links it; `None` when that could not be read.
    pub uses: Option<EntryLinked>,
}

/// An entry's texts in the form search and name matching read.
struct Keys {
    name: String,
    words: Vec<String>,
}

/// The form text is searched in: curly marks read as the straight ones a
/// keyboard types.
fn fold(text: &str) -> String {
    search_key(text)
        .replace(['\u{2018}', '\u{2019}'], "'")
        .replace(['\u{201c}', '\u{201d}'], "\"")
}

fn changed_at(at: Timestamp) -> String {
    let (now, offset) = (OffsetDateTime::now_utc(), local_offset());
    let day = day_in_a_line(at, now, offset);
    format!("changed {day} {}", clock(at, offset))
}

/// The start of an identity, enough to tell two entries apart on screen.
fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// What the operator has left alone since a write was sent, so its answer may
/// take it.
#[derive(Clone, Copy)]
struct Untouched {
    selection: bool,
    focus: bool,
}

/// An entry that cannot be read.
pub(crate) struct Damaged<K: EntryKind> {
    pub id: K::Id,
    pub archived: bool,
}

pub(crate) struct Listing<K: EntryKind> {
    pub entries: Vec<Entry<K>>,
    pub damaged: Vec<Damaged<K>>,
}

impl<K: EntryKind> Default for Listing<K> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            damaged: Vec::new(),
        }
    }
}

/// An entry's saved states, oldest first.
pub(crate) type Revisions<C> = Vec<PlanningHistoryEntry<NamedContent<C>>>;

/// Where one kind is read and written. Asking must not block, and a write is
/// sent when it is asked for.
pub(crate) trait Source<K: EntryKind> {
    fn list(&self) -> StoreFuture<Listing<K>>;
    fn create(&self, name: String, content: K::Content) -> StoreFuture<K::Id>;
    /// Saves a new name over `expected`.
    fn rename(
        &self,
        id: K::Id,
        name: String,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<K::Content>>;
    /// Saves new content over `expected`.
    fn save(
        &self,
        id: K::Id,
        content: K::Content,
        session: HistorySessionId,
        expected: RevisionId,
    ) -> StoreFuture<Head<K::Content>>;
    /// Saves new content over `expected` with a new picture for one Slide. Only
    /// a kind with pictures takes one.
    fn save_picture(
        &self,
        _: K::Id,
        _: K::Content,
        _: PresentationSlideId,
        _: AssetUpload,
        _: HistorySessionId,
        _: RevisionId,
    ) -> StoreFuture<Head<K::Content>> {
        Box::pin(async {
            Err(StorageError::InvalidInput {
                field: "picture",
                reason: "not taken",
            })
        })
    }
    /// The stored bytes of one picture.
    fn read_picture(&self, asset: ManagedAssetId) -> StoreFuture<Vec<u8>> {
        Box::pin(async move {
            Err(StorageError::NotFound {
                kind: RecordKind::ManagedAsset,
                id: asset.entity(),
            })
        })
    }
    fn history(&self, id: K::Id) -> StoreFuture<Revisions<K::Content>>;
    /// Saves an earlier revision as a new one over `expected`.
    fn restore(&self, revision: RevisionId, expected: RevisionId) -> StoreFuture<Head<K::Content>>;
    fn archive(&self, id: K::Id) -> StoreFuture<()>;
    fn unarchive(&self, id: K::Id) -> StoreFuture<()>;
    fn delete(&self, id: K::Id) -> StoreFuture<()>;
    /// What links the entry in any revision.
    fn references(&self, id: K::Id) -> StoreFuture<Vec<ReferenceKind>>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum State {
    Loading,
    Ready,
    Unavailable(SharedString),
}

/// The new entry that has not been stored.
struct Draft<K: EntryKind> {
    content: K::Content,
    saving: bool,
}

/// Where the keyboard goes once the next frame is drawn.
enum Target<K: EntryKind> {
    Row(K::Id),
    /// The row of an entry asked for from elsewhere, brought into the list
    /// first.
    Linked(K::Id),
    New,
    Name,
}

/// What an entry's menu and buttons ask for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    History,
    Duplicate,
    Archive,
    Restore,
    Delete,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::History => "History",
            Self::Duplicate => "Duplicate",
            Self::Archive => "Archive",
            Self::Restore => "Restore",
            Self::Delete => "Delete permanently",
        }
    }
}

/// What the operator is told when storage refuses or fails.
fn copy(error: &StorageError) -> &'static str {
    match error {
        StorageError::AlreadyArchived { .. } => "It\u{2019}s already archived.",
        StorageError::NotArchived { .. } => "It isn\u{2019}t archived.",
        StorageError::NotFound { .. } => "It\u{2019}s no longer here.",
        StorageError::ReusableContentRefused(ReusableContentError::Referenced(_)) => {
            "A Mass plan or template still links it."
        }
        StorageError::RevisionIntegrity { .. } => "This entry can\u{2019}t be read.",
        StorageError::MissingReference {
            kind: RecordKind::ManagedAsset,
            ..
        } => "A picture it uses is missing from the parish database, so nothing was written.",
        _ => "The change couldn\u{2019}t be written to the parish database.",
    }
}

pub(crate) struct Browser<K: EntryKind> {
    source: Rc<dyn Source<K>>,
    picker: Rc<dyn FilePicker>,
    overlays: OverlayHost,
    state: State,
    listing: Listing<K>,
    /// Each readable entry's search texts, made when the list was read.
    keys: HashMap<K::Id, Keys>,
    library: Entity<LibraryStore>,
    busy: bool,
    /// The editor of the selected entry.
    open: Option<editing::Open<K>>,
    /// The editor being written on its way out.
    departing: Option<Task<()>>,
    /// An editor that was left and is still being written.
    retiring: Option<Task<()>>,
    /// The read in flight; replacing it drops the older answer.
    load: Option<Task<()>>,
    /// A read asked for while a write was in flight, done after it.
    stale: bool,
    /// Whether the page is on screen.
    shown: bool,
    search: FieldState,
    name: FieldState,
    filters: Vec<SelectionState>,
    /// Each filter's chosen option.
    chosen: Vec<Option<usize>>,
    show_archived: bool,
    selected: Option<K::Id>,
    draft: Option<Draft<K>>,
    /// Where the operator goes once the new entry is stored or discarded.
    way_out: Option<Then>,
    row_focus: HashMap<K::Id, FocusHandle>,
    new_focus: FocusHandle,
    pending: Option<Target<K>>,
    /// Words asked for from elsewhere, which take the keyboard once their
    /// entry's editor is open.
    words: Option<(K::Id, <K::Editor as Pane>::Words)>,
    list_scroll: Scroll,
    detail_scroll: Scroll,
    /// The entry the detail pane last drew.
    drawn: Option<K::Id>,
    /// The row the list last scrolled into view.
    revealed: Rc<Cell<Option<K::Id>>>,
    _subscriptions: [Subscription; 3],
}

impl<K: EntryKind> Browser<K> {
    /// A browser over `source`, loading once `library` has opened the parish
    /// database.
    pub(crate) fn new(
        source: Rc<dyn Source<K>>,
        library: &Entity<LibraryStore>,
        overlays: OverlayHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = FieldState::new(window, cx);
        let name = FieldState::new(window, cx);
        let weak = cx.weak_entity();
        let searched = search.subscribe(cx, move |_, cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        });
        let weak = cx.weak_entity();
        let named = name.subscribe(cx, move |_, cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        });
        let follow = cx.observe(library, |this: &mut Self, library, cx| {
            let state = library.read(cx).state().clone();
            this.follow(&state, cx);
        });
        let filters: Vec<SelectionState> = K::filters()
            .into_iter()
            .map(|filter| {
                let choices = std::iter::once(filter.all)
                    .chain(filter.options)
                    .map(Choice::new)
                    .collect();
                SelectionState::new(choices, Some(0), cx)
            })
            .collect();
        let mut browser = Self {
            source,
            picker: Rc::new(SystemPicker),
            overlays,
            state: State::Loading,
            listing: Listing::default(),
            keys: HashMap::new(),
            library: library.clone(),
            busy: false,
            open: None,
            departing: None,
            retiring: None,
            load: None,
            stale: false,
            shown: false,
            search,
            name,
            chosen: vec![None; filters.len()],
            filters,
            show_archived: false,
            selected: None,
            draft: None,
            way_out: None,
            row_focus: HashMap::new(),
            new_focus: cx.focus_handle().tab_stop(true),
            pending: None,
            words: None,
            list_scroll: Scroll::new(),
            detail_scroll: Scroll::new(),
            drawn: None,
            revealed: Rc::default(),
            _subscriptions: [searched, named, follow],
        };
        let state = library.read(cx).state().clone();
        browser.follow(&state, cx);
        browser
    }

    /// Replaces the file dialog, for a test.
    #[cfg(test)]
    pub(crate) fn set_picker(&mut self, picker: Rc<dyn FilePicker>) {
        self.picker = picker;
    }

    fn follow(&mut self, state: &LibraryState, cx: &mut Context<Self>) {
        match state {
            LibraryState::Loading => {}
            LibraryState::Unavailable(message) => {
                self.state = State::Unavailable(message.clone());
                cx.notify();
            }
            LibraryState::Ready => {
                if self.state != State::Ready && self.load.is_none() {
                    self.reload(cx);
                }
            }
        }
    }

    /// Reads the list again, after the write in flight if there is one.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            self.stale = true;
            return;
        }
        if !self.can_retry(cx) {
            return;
        }
        if self.state != State::Ready {
            self.state = State::Loading;
        }
        let read = self.source.list();
        self.load = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                this.load = None;
                this.apply(read, cx);
            });
        }));
        cx.notify();
    }

    /// Whether there is an open database to read again.
    fn can_retry(&self, cx: &gpui::App) -> bool {
        *self.library.read(cx).state() == LibraryState::Ready
    }

    fn apply(&mut self, read: Result<Listing<K>, StorageError>, cx: &mut Context<Self>) {
        match read {
            Ok(listing) => {
                self.keys = listing
                    .entries
                    .iter()
                    .map(|entry| {
                        let keys = Keys {
                            name: fold(&entry.name),
                            words: K::words(&entry.content).into_iter().map(fold).collect(),
                        };
                        (entry.id, keys)
                    })
                    .collect();
                self.listing = listing;
                self.state = State::Ready;
                // What the open editor wrote is newer than a read in flight,
                // unless the store has passed it.
                if let Some(open) = self.open.as_ref().filter(|open| !open.saving.conflicted()) {
                    let (id, head) = (open.id, open.saving.head());
                    self.absorb(id, head, cx);
                }
                if self.selected.is_some_and(|id| !self.holds(id)) {
                    self.selected = None;
                }
            }
            Err(error) => {
                eprintln!("the parish {} did not load: {error}", K::TITLE);
                let message = format!("The parish {} couldn\u{2019}t be read.", K::TITLE);
                self.state = State::Unavailable(message.into());
            }
        }
        cx.notify();
    }

    fn holds(&self, id: K::Id) -> bool {
        self.entry(id).is_some() || self.listing.damaged.iter().any(|entry| entry.id == id)
    }

    pub(crate) fn entry(&self, id: K::Id) -> Option<&Entry<K>> {
        self.listing.entries.iter().find(|entry| entry.id == id)
    }

    #[cfg(test)]
    pub(crate) fn state(&self) -> &State {
        &self.state
    }

    #[cfg(test)]
    pub(crate) fn listing(&self) -> &Listing<K> {
        &self.listing
    }

    #[cfg(test)]
    pub(crate) fn selected(&self) -> Option<K::Id> {
        self.selected
    }

    #[cfg(test)]
    pub(crate) fn search_field(&self) -> &FieldState {
        &self.search
    }

    #[cfg(test)]
    pub(crate) fn row_is_focused(&self, id: K::Id, window: &Window) -> bool {
        self.row_focus
            .get(&id)
            .is_some_and(|handle| handle.is_focused(window))
    }

    fn query(&self, cx: &gpui::App) -> String {
        fold(self.search.value(cx).trim())
    }

    /// Whether search or a filter hides anything.
    fn narrowed(&self, cx: &gpui::App) -> bool {
        !self.query(cx).is_empty() || self.chosen.iter().any(Option::is_some)
    }

    /// The readable entries listed now, by name.
    pub(crate) fn visible(&self, cx: &gpui::App) -> Vec<&Entry<K>> {
        let query = self.query(cx);
        let mut shown: Vec<&Entry<K>> = self
            .listing
            .entries
            .iter()
            .filter(|entry| self.show_archived || !entry.archived)
            .filter(|entry| {
                self.chosen.iter().enumerate().all(|(filter, chosen)| {
                    chosen.is_none_or(|option| K::passes(&entry.content, filter, option))
                })
            })
            .filter(|entry| {
                query.is_empty()
                    || self.keys.get(&entry.id).is_some_and(|keys| {
                        std::iter::once(&keys.name)
                            .chain(&keys.words)
                            .any(|text| text.contains(&query))
                    })
            })
            .collect();
        shown.sort_by_cached_key(|entry| (search_key(&entry.name), entry.id.to_string()));
        shown
    }

    /// The unreadable entries listed now: nothing can be matched against them.
    fn visible_damaged(&self, cx: &gpui::App) -> Vec<&Damaged<K>> {
        if self.narrowed(cx) {
            return Vec::new();
        }
        self.listing
            .damaged
            .iter()
            .filter(|entry| self.show_archived || !entry.archived)
            .collect()
    }

    fn visible_ids(&self, cx: &gpui::App) -> Vec<K::Id> {
        let readable = self.visible(cx).into_iter().map(|entry| entry.id);
        readable
            .chain(self.visible_damaged(cx).into_iter().map(|entry| entry.id))
            .collect()
    }

    /// The row that takes over if `id`'s leaves the list.
    fn neighbor(&self, id: K::Id, cx: &gpui::App) -> Option<K::Id> {
        let shown = self.visible_ids(cx);
        let at = shown.iter().position(|row| *row == id)?;
        let before = at.checked_sub(1).and_then(|at| shown.get(at));
        shown.get(at + 1).or(before).copied()
    }

    /// The other entries with `entry`'s name.
    fn namesakes<'a>(&'a self, entry: &'a Entry<K>) -> impl Iterator<Item = &'a Entry<K>> {
        let name = self.keys.get(&entry.id).map(|keys| &keys.name);
        self.listing.entries.iter().filter(move |other| {
            other.id != entry.id && self.keys.get(&other.id).map(|keys| &keys.name) == name
        })
    }

    /// The entry's meta line. Where another entry has its name and meta too, it
    /// also says when this one was last changed, or its identity when that is
    /// the same.
    fn meta_line(&self, entry: &Entry<K>) -> String {
        let meta = K::meta(&entry.content);
        let twins: Vec<_> = self
            .namesakes(entry)
            .filter(|other| K::meta(&other.content) == meta)
            .collect();
        if twins.is_empty() {
            return meta;
        }
        let when = changed_at(entry.edited_at);
        if twins
            .iter()
            .any(|other| changed_at(other.edited_at) == when)
        {
            format!("{meta}, {}", short(&entry.id.to_string()))
        } else {
            format!("{meta}, {when}")
        }
    }

    /// The entry's name, with what tells it apart when another shares it.
    pub(crate) fn described(&self, id: K::Id) -> String {
        let Some(entry) = self.entry(id) else {
            return format!("unreadable entry {}", short(&id.to_string()));
        };
        if self.namesakes(entry).next().is_some() {
            format!("{} ({})", entry.name, self.meta_line(entry))
        } else {
            entry.name.clone()
        }
    }

    /// The name a duplicate is offered: the first "(copy)" no entry has.
    fn copy_name(&self, name: &str) -> String {
        let taken = |candidate: &str| {
            let key = fold(candidate);
            self.keys.values().any(|keys| keys.name == key)
        };
        let mut candidate = format!("{name} (copy)");
        let mut number = 1;
        while taken(&candidate) {
            number += 1;
            candidate = format!("{name} (copy {number})");
        }
        candidate
    }

    pub(crate) fn set_show_archived(&mut self, show: bool, cx: &mut Context<Self>) {
        self.show_archived = show;
        cx.notify();
    }

    pub(crate) fn choose_filter(
        &mut self,
        filter: usize,
        option: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        if let Some(chosen) = self.chosen.get_mut(filter) {
            *chosen = option;
        }
        if let Some(state) = self.filters.get(filter) {
            state.select(option.map_or(0, |option| option + 1), cx);
        }
        cx.notify();
    }

    /// Resets the search and every filter.
    pub(crate) fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.set_value("", window, cx);
        for filter in 0..self.chosen.len() {
            self.choose_filter(filter, None, cx);
        }
    }

    /// **Clear** was pressed. Its button goes away, so the search takes the
    /// keyboard.
    fn clear_by_hand(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear(window, cx);
        self.search.focus(window, cx);
    }

    /// A row was taken.
    pub(crate) fn choose(&mut self, id: K::Id, window: &mut Window, cx: &mut Context<Self>) {
        let same = self.open.as_ref().is_some_and(|open| open.id == id);
        if self.draft.is_none() && (same || !self.unsettled(cx)) {
            self.selected = Some(id);
            cx.notify();
            return;
        }
        let browser = cx.weak_entity();
        let then: Then = Rc::new(move |_, cx| {
            let _ = browser.update(cx, |this, cx| {
                this.selected = Some(id);
                this.pending = Some(Target::Row(id));
                cx.notify();
            });
        });
        self.leave_then(then, false, window, cx);
    }

    /// Selects `id` and takes the keyboard to its row, for a link from
    /// elsewhere.
    pub(crate) fn show(&mut self, id: K::Id, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.pending = Some(Target::Linked(id));
        cx.notify();
    }

    /// [`Self::show`], with the keyboard in `words` of the entry.
    pub(crate) fn show_words(
        &mut self,
        id: K::Id,
        words: <K::Editor as Pane>::Words,
        cx: &mut Context<Self>,
    ) {
        self.show(id, cx);
        self.words = Some((id, words));
    }

    /// Clears the search and filters, and shows archived entries, when one of
    /// them hides `id`.
    fn bring_into_view(&mut self, id: K::Id, window: &mut Window, cx: &mut Context<Self>) {
        if self.visible_ids(cx).contains(&id) {
            return;
        }
        self.clear(window, cx);
        let entries = self.listing.entries.iter();
        let damaged = self.listing.damaged.iter();
        let archived = entries
            .map(|entry| (entry.id, entry.archived))
            .chain(damaged.map(|entry| (entry.id, entry.archived)))
            .any(|held| held == (id, true));
        self.show_archived |= archived;
        cx.notify();
    }

    /// Whether a new entry is being named.
    pub(crate) fn drafting(&self) -> bool {
        self.draft.is_some()
    }

    /// Whether leaving now would lose typed text.
    pub(crate) fn unsaved(&self, cx: &gpui::App) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.saving || !self.name.value(cx).trim().is_empty())
    }

    /// Starts a new entry. Nothing is stored until it has a name.
    pub(crate) fn start_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state != State::Ready || self.overlays.depth(cx) > 0 {
            return;
        }
        if self.unsettled(cx) {
            let browser = cx.weak_entity();
            let then: Then = Rc::new(move |window, cx| {
                let _ = browser.update(cx, |this, cx| this.start_new(window, cx));
            });
            self.leave_editor_then(then, false, window, cx);
            return;
        }
        if self.draft.is_none() {
            self.close_editor(cx);
            self.name.set_value("", window, cx);
            self.draft = Some(Draft {
                content: K::blank(&self.chosen),
                saving: false,
            });
            self.detail_scroll
                .handle()
                .set_offset(point(px(0.0), px(0.0)));
        }
        self.pending = Some(Target::Name);
        cx.notify();
    }

    fn discard_draft(&mut self, cx: &mut Context<Self>) {
        self.draft = None;
        self.way_out = None;
        cx.notify();
    }

    /// Runs `then` once no typed text stands in the way, asking about any there
    /// is. `quiet` drops it unasked, where a question would not be seen.
    pub(crate) fn leave_then(
        &mut self,
        then: Then,
        quiet: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(draft) = &self.draft {
            if !quiet && draft.saving {
                self.way_out = Some(then);
                return;
            }
            if !quiet && self.unsaved(cx) {
                let browser = cx.weak_entity();
                // Deferred: a dialog that closes now would take focus back.
                window.defer(cx, move |window, cx| {
                    let _ = browser.update(cx, |this, cx| this.ask_to_leave(then, window, cx));
                });
                return;
            }
            self.discard_draft(cx);
        }
        self.leave_editor_then(then, quiet, window, cx);
    }

    /// Escape or **Cancel** on the new entry.
    fn cancel_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let browser = cx.weak_entity();
        let then: Then = Rc::new(move |_, cx| {
            let _ = browser.update(cx, |this, cx| {
                this.pending = Some(this.selected.map_or(Target::New, Target::Row));
                cx.notify();
            });
        });
        self.leave_then(then, false, window, cx);
    }

    /// Stores the new entry under the typed name.
    pub(crate) fn submit_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.value(cx).trim().to_owned();
        let Some(draft) = self.draft.as_ref().filter(|draft| !draft.saving) else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let content = draft.content.clone();
        let done = format!("Created {name}.");
        let started = self.write(
            self.selected,
            |source| source.create(name, content),
            window,
            cx,
            move |this, outcome, untouched, window, cx| match outcome {
                Ok(id) => {
                    this.draft = None;
                    this.show_new(id, untouched.focus, window, cx);
                    let overlays = this.overlays.clone();
                    let then = this.way_out.take();
                    window.defer(cx, move |window, cx| {
                        if let Some(then) = then {
                            then(window, cx);
                        }
                        // Last, since leaving a page takes back its confirmations.
                        cx.defer(move |cx| overlays.notify(Toast::confirmation(done), cx));
                    });
                }
                Err(message) => {
                    if let Some(draft) = &mut this.draft {
                        draft.saving = false;
                    }
                    this.way_out = None;
                    this.fail("Couldn\u{2019}t save.", &message, cx);
                }
            },
        );
        if started && let Some(draft) = &mut self.draft {
            draft.saving = true;
        }
    }

    /// Selects a just stored entry and, with `focus`, puts the keyboard on its
    /// row.
    fn show_new(&mut self, id: K::Id, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible_ids(cx).contains(&id) {
            self.clear(window, cx);
        }
        self.selected = Some(id);
        if focus {
            self.pending = Some(Target::Row(id));
        }
    }

    fn fail(&self, lead: &str, message: &str, cx: &mut Context<Self>) {
        let failure = format!("{lead} {message}");
        self.overlays.notify(Toast::failure(failure), cx);
    }

    /// Sends one write, reads the list again and then answers `done`, saying
    /// whether the selection is still `from` and the keyboard has not moved.
    /// False, with a toast, while another write is in flight.
    fn write<T: 'static>(
        &mut self,
        from: Option<K::Id>,
        ask: impl FnOnce(&dyn Source<K>) -> StoreFuture<T>,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(
            &mut Self,
            Result<T, SharedString>,
            Untouched,
            &mut Window,
            &mut Context<Self>,
        ) + 'static,
    ) -> bool {
        if self.busy {
            self.overlays.notify(Toast::failure(BUSY), cx);
            return false;
        }
        self.busy = true;
        let focused = window.focused(cx);
        // A read already in flight would be older than this write.
        self.load = None;
        let answer = ask(self.source.as_ref());
        let source = self.source.clone();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = answer.await.map_err(|error| {
                eprintln!("a {} write failed: {error}", K::TITLE);
                SharedString::from(copy(&error))
            });
            let read = source.list().await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                let untouched = Untouched {
                    selection: this.selected == from,
                    // Nothing focused: what had it is gone, so none is taken.
                    focus: window
                        .focused(cx)
                        .is_none_or(|now| focused.as_ref() == Some(&now)),
                };
                this.apply(read, cx);
                done(this, outcome, untouched, window, cx);
                if std::mem::take(&mut this.stale) {
                    this.reload(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        true
    }

    /// Runs an action of the entry `id`.
    pub(crate) fn act_on(
        &mut self,
        id: K::Id,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A copy is of what is stored, so what is typed is written first.
        if action == Action::Duplicate && self.settle_before(id, action, window, cx) {
            return;
        }
        match action {
            Action::History => self.show_history(id, window, cx),
            Action::Duplicate => self.ask_duplicate(id, window, cx),
            Action::Archive => self.set_archived(id, true, self.selected, true, window, cx),
            Action::Restore => self.set_archived(id, false, self.selected, true, window, cx),
            Action::Delete => self.ask_delete(id, window, cx),
        }
    }

    /// Writes what is typed into `id` before running `action` on it. True when
    /// the action has to wait.
    fn settle_before(
        &mut self,
        id: K::Id,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let waits = self.unsettled(cx) && self.open.as_ref().is_some_and(|open| open.id == id);
        if waits {
            let browser = cx.weak_entity();
            let then: Then = Rc::new(move |window, cx| {
                let _ = browser.update(cx, |this, cx| this.act_on(id, action, window, cx));
            });
            self.leave_editor_then(then, false, window, cx);
        }
        waits
    }

    /// Archives or restores at once; with `offer` the toast has **Undo**. The
    /// selection moves only if it is still `from`.
    fn set_archived(
        &mut self,
        id: K::Id,
        archive: bool,
        from: Option<K::Id>,
        offer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What is typed is written first, in either direction: the selection
        // may move, and an archived entry takes no save.
        if self.unsettled(cx) {
            let browser = cx.weak_entity();
            let then: Then = Rc::new(move |window, cx| {
                let _ = browser.update(cx, |this, cx| {
                    this.set_archived(id, archive, from, offer, window, cx);
                });
            });
            self.leave_editor_then(then, false, window, cx);
            return;
        }
        // Nothing may be typed while the write runs.
        self.close_editor(cx);
        let name = self.described(id);
        let done = if archive {
            format!("Archived {name}. Mass plans that use it keep it.")
        } else {
            format!("Restored {name}.")
        };
        let neighbor = self.neighbor(id, cx);
        self.write(
            from,
            |source| {
                if archive {
                    source.archive(id)
                } else {
                    source.unarchive(id)
                }
            },
            window,
            cx,
            move |this, outcome, untouched, _, cx| {
                let mine = untouched.selection && this.draft.is_none();
                let mut row = Some(id);
                match outcome {
                    Ok(()) => {
                        if mine && archive && !this.show_archived {
                            this.selected = neighbor;
                            row = neighbor;
                        } else if mine {
                            this.selected = Some(id);
                        }
                        let left = this.selected;
                        let toast = Toast::confirmation(done);
                        let toast = if offer {
                            let browser: WeakEntity<Self> = cx.weak_entity();
                            toast.undo("Undo", move |window, cx| {
                                let _ = browser.update(cx, |this, cx| {
                                    this.set_archived(id, !archive, left, false, window, cx);
                                });
                            })
                        } else {
                            toast
                        };
                        this.overlays.notify(toast, cx);
                    }
                    Err(message) => this.fail("Couldn\u{2019}t save.", &message, cx),
                }
                if mine && untouched.focus {
                    this.pending = Some(row.map_or(Target::New, Target::Row));
                }
            },
        );
    }

    /// Stores a copy of `id` named `name`, then closes the naming `surface`.
    fn duplicate(
        &mut self,
        id: K::Id,
        name: String,
        surface: usize,
        dismissed: Rc<Cell<bool>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A second Enter before the first copy is stored.
        if self.busy {
            return;
        }
        let Some(entry) = self.entry(id) else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let content = K::copy_of(&entry.content);
        let done = format!("Created {name}.");
        // Nothing may be typed while the write runs, which moves the selection.
        self.close_editor(cx);
        self.write(
            self.selected,
            |source| source.create(name, content),
            window,
            cx,
            move |this, outcome, untouched, window, cx| match outcome {
                Ok(id) => {
                    // The keyboard is in the dialog unless it was closed.
                    let open = !dismissed.get();
                    if open {
                        this.overlays.close(surface, window, cx);
                    }
                    if untouched.selection && this.draft.is_none() {
                        this.show_new(id, open, window, cx);
                    }
                    this.overlays.notify(Toast::confirmation(done), cx);
                }
                Err(message) => this.fail("Couldn\u{2019}t save.", &message, cx),
            },
        );
    }

    fn delete(&mut self, id: K::Id, window: &mut Window, cx: &mut Context<Self>) {
        let done = format!("Deleted {} permanently.", self.described(id));
        let neighbor = self.neighbor(id, cx);
        self.write(
            self.selected,
            |source| source.delete(id),
            window,
            cx,
            move |this, outcome, untouched, _, cx| {
                let mine = untouched.selection && this.draft.is_none();
                let target = match outcome {
                    Ok(()) => {
                        this.row_focus.remove(&id);
                        if mine {
                            this.selected = neighbor;
                        }
                        this.overlays.notify(Toast::confirmation(done), cx);
                        neighbor.map_or(Target::New, Target::Row)
                    }
                    Err(message) => {
                        this.fail("Couldn\u{2019}t delete.", &message, cx);
                        Target::Row(id)
                    }
                };
                if mine && untouched.focus {
                    this.pending = Some(target);
                }
            },
        );
    }

    /// Another page took this one's place.
    pub(crate) fn leave(&mut self, cx: &mut Context<Self>) {
        self.shown = false;
        self.pending = None;
        self.words = None;
        self.set_aside(cx);
        if self.draft.is_some() && !self.unsaved(cx) {
            self.discard_draft(cx);
        }
        if !self.unsettled(cx) {
            self.close_editor(cx);
        }
    }
}
