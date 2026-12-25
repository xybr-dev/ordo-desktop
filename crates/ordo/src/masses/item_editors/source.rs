//! Where a response or General Presentation item takes its content from: the
//! Library entry it follows, its own changed copy of one, or words written for
//! this Mass only. Nothing is ever merged, and the Library is never written.

use std::collections::HashMap;

use domain::{
    identity::{MassItemId, MassPlanId, RevisionId},
    mass_planning::{
        EntryRevisions, EntrySource, ItemContent, LinkedEntry, LocalContent, MassPlanError,
        MassPlans, OnLocalContent,
    },
    projected_header::HeaderChoice,
    reusable_content::{Exchange, LiturgicalRole, Response, ResponseContent},
    song_library::match_key,
};
use gpui::{
    AnyElement, App, Context, EventEmitter, ParentElement, Styled, Subscription, Task, Window, div,
    prelude::*, rgb,
};
use ui::{overlay::Overlay, primitives::field::FieldState};

use super::Planner;
use crate::{
    masses::{
        editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
        index::store::Entries,
    },
    songs::{
        search_box::{Choose, SearchBox, search_box},
        store::fresh_entity,
    },
    three_panes::{Look, PaneOwner as _},
};

/// Enough entries to choose from without pushing the item's content far down.
const PICKER_ROWS: usize = 8;

/// The operator asked to see the entry `entry` of `item` in the Library.
pub(in crate::masses) struct OpenInLibrary {
    pub entry: LinkedEntry,
    pub item: MassItemId,
}

impl EventEmitter<OpenInLibrary> for Planner {}

/// One entry of the Library.
pub(super) struct Listed {
    entry: LinkedEntry,
    /// Its name, current revision and content; `None` when it can't be read.
    readable: Option<(String, RevisionId, LocalContent)>,
    archived: bool,
}

/// The entry picker that is up.
struct Picking {
    item: MassItemId,
    field: FieldState,
    active: usize,
    _typed: Subscription,
}

/// What the pane has read of the Library, and the picker over it.
#[derive(Default)]
pub(super) struct Shelf {
    /// `None` until read.
    listed: Option<Result<Vec<Listed>, ()>>,
    /// Revisions that are no longer their entry's current one; `None` while
    /// being read.
    earlier: HashMap<RevisionId, Option<Result<LocalContent, ()>>>,
    reading: Option<Task<()>>,
    picking: Option<Picking>,
}

/// An item's source, whichever kind of entry it takes.
pub(super) enum Source {
    Unset,
    Linked(LinkedEntry),
    Changed(LinkedEntry, RevisionId, LocalContent),
    Own(LocalContent),
}

impl Source {
    pub(super) fn of(content: &ItemContent) -> Option<Self> {
        fn of<E: Copy, C: Clone>(
            source: &EntrySource<E, C>,
            entry: fn(E) -> LinkedEntry,
            content: fn(C) -> LocalContent,
        ) -> Source {
            match source {
                EntrySource::Unset => Source::Unset,
                EntrySource::Linked(id) => Source::Linked(entry(*id)),
                EntrySource::Changed {
                    entry: id,
                    base,
                    content: held,
                } => Source::Changed(entry(*id), *base, content(held.clone())),
                EntrySource::Own(held) => Source::Own(content(held.clone())),
            }
        }
        match content {
            ItemContent::Response { source, .. } => {
                Some(of(source, LinkedEntry::Response, LocalContent::Response))
            }
            ItemContent::GeneralPresentation { source, .. } => Some(of(
                source,
                LinkedEntry::Presentation,
                LocalContent::Presentation,
            )),
            _ => None,
        }
    }

    fn entry(&self) -> Option<LinkedEntry> {
        match self {
            Self::Linked(entry) | Self::Changed(entry, ..) => Some(*entry),
            Self::Unset | Self::Own(_) => None,
        }
    }

    /// The content the item holds itself, and whether it is for this Mass
    /// only rather than a copy.
    pub(super) fn held(&self) -> Option<(&LocalContent, bool)> {
        match self {
            Self::Changed(_, _, content) => Some((content, false)),
            Self::Own(content) => Some((content, true)),
            Self::Unset | Self::Linked(_) => None,
        }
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
        _ => None,
    }
}

fn listed((responses, presentations): Entries) -> Vec<Listed> {
    let mut listed = Vec::new();
    listed.extend(responses.entries.iter().map(|record| {
        let entry = &record.entry;
        Listed {
            entry: LinkedEntry::Response(entry.id()),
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
        readable: None,
        archived,
    }));
    listed
}

impl Shelf {
    /// Takes the picker down, as when another item is selected.
    pub(super) fn close(&mut self) {
        self.picking = None;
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

    /// The current revision of every entry that can be read.
    fn latest(&self) -> EntryRevisions {
        let readable = self.all().iter().filter_map(|held| {
            let (_, revision, _) = held.readable.as_ref()?;
            Some((held.entry, *revision))
        });
        readable.collect()
    }

    /// The entries of the kind of `content` that can be chosen for a Mass in
    /// `language` and match `typed`: those in that language first, then by name.
    fn offered(
        &self,
        content: &ItemContent,
        language: &str,
        typed: &str,
    ) -> Vec<(LinkedEntry, String, Option<String>)> {
        let typed = match_key(typed);
        let mut offered: Vec<_> = self
            .all()
            .iter()
            .filter(|held| !held.archived)
            .filter_map(|held| {
                let (name, _, stored) = held.readable.as_ref()?;
                let spoken = match (content, stored) {
                    (ItemContent::Response { .. }, LocalContent::Response(stored)) => {
                        Some(stored.language.clone())
                    }
                    (ItemContent::GeneralPresentation { .. }, LocalContent::Presentation(_)) => {
                        None
                    }
                    _ => return None,
                };
                let matches = match_key(name).contains(&typed);
                matches.then(|| (held.entry, name.clone(), spoken))
            })
            .collect();
        offered.sort_by_cached_key(|(_, name, spoken)| {
            let other = spoken.as_deref().is_some_and(|spoken| spoken != language);
            (other, match_key(name))
        });
        offered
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
            let read = asked.await;
            let _ = planner.update(cx, |planner, cx| {
                let shelf = &mut planner.editors.shelf;
                shelf.reading = None;
                shelf.listed = Some(read.map(listed).map_err(|error| {
                    eprintln!("the Library's entries could not be read: {error}");
                }));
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
        if let Some(read) = self.editors.shelf.earlier.get(&revision) {
            return read.clone();
        }
        self.editors.shelf.earlier.insert(revision, None);
        let asked = self.store().read(cx).revision(entry, revision);
        cx.spawn(async move |planner, cx| {
            let read = asked.await.map_err(|error| {
                eprintln!("an entry's revision could not be read: {error}");
            });
            let _ = planner.update(cx, |planner, cx| {
                planner.editors.shelf.earlier.insert(revision, Some(read));
                cx.notify();
            });
        })
        .detach();
        None
    }

    fn source_of(&self, id: MassItemId, cx: &App) -> Option<Source> {
        let content = self.draft().session.read(cx).content();
        Source::of(content.sections.item(id)?.content())
    }

    fn bound(&self, entry: LinkedEntry, cx: &App) -> Option<RevisionId> {
        let content = self.draft().session.read(cx).content();
        content.bindings.get(&entry).copied()
    }

    /// The source of `item`, what can be done about it, and the content to
    /// show below, when there is one.
    pub(super) fn source_part(
        &mut self,
        id: MassItemId,
        item: &ItemContent,
        look: Look,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<LocalContent>) {
        self.read_shelf(cx);
        let source = Source::of(item).unwrap_or(Source::Unset);
        let entry = source.entry();
        let held = entry.and_then(|entry| self.editors.shelf.find(entry));
        let name = held.and_then(|held| held.readable.as_ref());
        let current = name.map(|(_, revision, _)| *revision);
        let name = name.map_or("entry", |(name, _, _)| name.as_str());
        let heading = match &source {
            Source::Unset => "Nothing chosen yet.".to_owned(),
            Source::Linked(_) => format!("From the Library: {name}"),
            Source::Changed(..) => {
                format!("Changed for this Mass, from the Library\u{2019}s {name}")
            }
            Source::Own(_) => "Written for this Mass only.".to_owned(),
        };
        let mut notes: Vec<&'static str> = Vec::new();
        let readable = current.is_some();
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
        let mut newer = false;
        let bound = entry.and_then(|entry| self.bound(entry, cx));
        match &source {
            Source::Linked(_) if current.is_some() && current != bound => {
                newer = true;
                notes.push(
                    "The Library has a newer version. This Mass shows the earlier one until \
                     you take it, for every item that follows the entry.",
                );
            }
            Source::Changed(_, base, _) if current.is_some_and(|at| at != *base) => {
                notes.push("The Library\u{2019}s entry changed after this copy was made.");
            }
            _ => {}
        }
        let content = match &source {
            Source::Linked(entry) => {
                let shown = bound.and_then(|at| self.at_revision(*entry, at, cx));
                if matches!(shown, Some(Err(()))) && readable {
                    notes.push("The version this Mass uses can\u{2019}t be read.");
                }
                shown.and_then(Result::ok)
            }
            _ => source.held().map(|(content, _)| content.clone()),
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
        let actions = self.source_actions(id, &source, content.is_some(), newer, look, cx);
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

    fn source_actions(
        &mut self,
        id: MassItemId,
        source: &Source,
        shown: bool,
        newer: bool,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let entry = source.entry();
        let listed = entry.is_some_and(|entry| self.editors.shelf.find(entry).is_some());
        let editable = self.editable();
        let mut actions = Vec::new();
        let mut offer = |planner: &mut Self,
                         wanted: bool,
                         key: &'static str,
                         label: &'static str,
                         press: fn(&mut Self, MassItemId, &mut Window, &mut Context<Self>),
                         cx: &mut Context<Self>| {
            if wanted {
                let press =
                    move |planner: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                        press(planner, id, window, cx);
                    };
                actions.push(planner.action(key, label, look, press, cx));
            }
        };
        let failed = matches!(self.editors.shelf.listed, Some(Err(())));
        offer(
            self,
            failed,
            "source-retry",
            "Try again",
            Self::read_again,
            cx,
        );
        let unset = matches!(source, Source::Unset);
        offer(
            self,
            editable && unset,
            "source-choose",
            "Choose from the Library",
            Self::open_picker,
            cx,
        );
        offer(
            self,
            editable && unset,
            "source-write",
            "Write for this Mass only",
            Self::write_own,
            cx,
        );
        offer(
            self,
            editable && !unset,
            "source-change",
            "Change",
            Self::open_picker,
            cx,
        );
        let linked = matches!(source, Source::Linked(_));
        offer(
            self,
            editable && linked && shown,
            "source-customize",
            "Customize for this Mass",
            Self::customize,
            cx,
        );
        offer(
            self,
            editable && linked && newer,
            "source-update",
            "Use the Library\u{2019}s newer version",
            Self::take_newer,
            cx,
        );
        offer(
            self,
            editable && matches!(source, Source::Changed(..)) && listed,
            "source-return",
            "Return to the Library\u{2019}s version",
            Self::return_to_library,
            cx,
        );
        offer(
            self,
            listed,
            "source-open",
            "Open in Library",
            Self::open_in_library,
            cx,
        );
        actions
    }

    fn read_again(&mut self, _: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        self.editors.shelf.listed = None;
        cx.notify();
    }

    fn open_in_library(&mut self, id: MassItemId, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.source_of(id, cx).and_then(|source| source.entry()) {
            cx.emit(OpenInLibrary { entry, item: id });
        }
    }

    fn open_picker(&mut self, id: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        let field = FieldState::new(window, cx);
        let planner = cx.weak_entity();
        let typed = field.subscribe(cx, move |_, cx| {
            let _ = planner.update(cx, |planner, cx| {
                if let Some(picking) = &mut planner.editors.shelf.picking {
                    picking.active = 0;
                }
                cx.notify();
            });
        });
        field.focus(window, cx);
        self.editors.shelf.picking = Some(Picking {
            item: id,
            field,
            active: 0,
            _typed: typed,
        });
        cx.notify();
    }

    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let open = self.editors.shelf.picking.take().is_some();
        if open {
            window.focus(&self.panes().middle_focus().clone(), cx);
            cx.notify();
        }
        open
    }

    /// What the picker of `id` offers now.
    fn offered(&self, id: MassItemId, cx: &App) -> Vec<(LinkedEntry, String, Option<String>)> {
        let content = self.draft().session.read(cx).content();
        let (Some(picking), Some(item)) = (&self.editors.shelf.picking, content.sections.item(id))
        else {
            return Vec::new();
        };
        let typed = picking.field.value(cx);
        let mut offered = self
            .editors
            .shelf
            .offered(item.content(), &content.language, &typed);
        offered.truncate(PICKER_ROWS);
        offered
    }

    fn picker_box(
        &mut self,
        id: MassItemId,
        item: &ItemContent,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let offered = self.offered(id, cx);
        let Some(picking) = &self.editors.shelf.picking else {
            return div().into_any_element();
        };
        let rows = offered
            .into_iter()
            .map(|(_, name, language)| (name, language))
            .collect::<Vec<_>>();
        let presentation = matches!(item, ItemContent::GeneralPresentation { .. });
        let name = if presentation {
            "General Presentation"
        } else {
            "Response or prayer"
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
            active: picking.active.min(rows.len().saturating_sub(1)),
            rows,
            reveal: None,
            none: Some("Nothing in the Library matches.".to_owned()),
            foot: "Archived entries aren\u{2019}t offered. Search to find more.",
        };
        let search = search_box(spec, look.environment, choose, move |window, cx| {
            let _ = weak.update(cx, |planner, cx| planner.close_picker(window, cx));
        });
        let keys = div()
            .w_full()
            .on_key_down(
                cx.listener(move |planner, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let count = planner.offered(id, cx).len();
                    let Some(picking) = &mut planner.editors.shelf.picking else {
                        return;
                    };
                    let active = picking.active;
                    match event.keystroke.key.as_str() {
                        "enter" if picking.field.focus_handle(cx).is_focused(window) => {
                            planner.pick(id, active, window, cx);
                        }
                        "down" if count > 0 => picking.active = (active + 1) % count,
                        "up" if count > 0 => picking.active = (active + count - 1) % count,
                        _ => return,
                    }
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(search);
        let weak = cx.weak_entity();
        // Escape closes the search before it reaches anything behind it.
        let keys = ui::overlay::escape_first(keys, move |window, cx| {
            weak.update(cx, |planner, cx| planner.close_picker(window, cx))
                .unwrap_or(false)
        });
        keys.into_any_element()
    }

    /// Asks before `apply` when it would drop words written for this Mass.
    fn unless_words_go(
        &mut self,
        words_go: bool,
        apply: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !words_go {
            apply(self, cx);
            return;
        }
        let planner = cx.weak_entity();
        let dialog = Overlay::dialog("Discard this Mass\u{2019}s words?")
            .description(
                "What was changed or written for this Mass in this item is dropped. Undo \
                 brings it back.",
            )
            .primary("Discard and continue", move |_, cx| {
                let _ = planner.update(cx, |planner, cx| apply(planner, cx));
            })
            .secondary("Keep them", |_, _| {});
        self.overlays().clone().open(dialog, window, cx);
    }

    /// Takes the entry at `at` of the picker.
    fn pick(&mut self, id: MassItemId, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((entry, ..)) = self.offered(id, cx).into_iter().nth(at) else {
            return;
        };
        self.close_picker(window, cx);
        let Some(source) = self.source_of(id, cx) else {
            return;
        };
        let holds = source.held().is_some();
        let words_go = match &source {
            Source::Own(content) => has_words(content),
            Source::Changed(_, _, copy) => {
                let shown = self.editors.shelf.find(entry);
                let shown = shown.and_then(|held| held.readable.as_ref());
                shown.is_none_or(|(_, _, content)| content != copy)
            }
            Source::Unset | Source::Linked(_) => false,
        };
        let local = if holds {
            OnLocalContent::Discard
        } else {
            OnLocalContent::Refuse
        };
        let latest = self.editors.shelf.latest();
        let apply = move |planner: &mut Self, cx: &mut Context<Self>| {
            let latest = latest.clone();
            planner.act(
                move |plans, plan, next| plans.link_entry(plan, next, id, entry, local, &latest),
                cx,
            );
        };
        self.unless_words_go(words_go, apply, window, cx);
    }

    fn write_own(&mut self, id: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.draft().session.read(cx).content();
        let found = content.sections.item(id);
        let Some(written) = found.and_then(|item| blank(item.content(), &content.language)) else {
            return;
        };
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        self.act(put(id, true, written), cx);
    }

    fn customize(&mut self, id: MassItemId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Source::Linked(entry)) = self.source_of(id, cx) else {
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
        let Some(entry) = self.source_of(id, cx).and_then(|source| source.entry()) else {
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
        let Some(Source::Changed(entry, _, copy)) = self.source_of(id, cx) else {
            return;
        };
        let latest = self.editors.shelf.latest();
        // The revision the item shows afterwards.
        let target = self
            .bound(entry, cx)
            .or_else(|| latest.get(&entry).copied());
        let shown = target.and_then(|at| self.at_revision(entry, at, cx));
        let words_go = shown.and_then(Result::ok).as_ref() != Some(&copy);
        window.focus(&self.panes().middle_focus().clone(), cx);
        let apply = move |planner: &mut Self, cx: &mut Context<Self>| {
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
        self.unless_words_go(words_go, apply, window, cx);
    }
}
