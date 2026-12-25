//! Masses → Upcoming, History and Archive (Decisions 37, 83 and 85).
//!
//! One [`MassesIndex`] lives as long as the shell. The shell picks the list;
//! everything inside the page is decided here. **New Celebration** is added to
//! the shell's header, and the other ways in to `model`'s menus.

mod clock;
mod delete;
mod model;
mod store;
#[cfg(test)]
mod tests;
mod view;

use std::{cell::Cell, collections::HashMap, rc::Rc};

#[cfg(test)]
use domain::identity::CelebrationId;
use domain::{civil::CivilDate, identity::ChoirId, mass_planning::PlanRecord};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Subscription, Task, Window,
};
use ui::{
    environment::UiEnvironment,
    overlay::{OverlayHost, Toast},
    primitives::{
        field::FieldState,
        selection::{Choice, SelectionState},
    },
    scroll::Scroll,
};

use crate::songs::LibraryStore;
pub(crate) use clock::{Clock, SystemClock};
pub(crate) use model::Tab;
use model::{Choirs, Filters, Group, Key, RowAction};
pub(crate) use store::MassesSource;
use store::{CHANGED, MassesStore, Stamp, Write};
pub(crate) use view::OpenTemplates;

/// The write that takes a change back, while the record is as it was left.
#[derive(Clone)]
struct Undo {
    record: PlanRecord,
    write: Write,
    /// What is said once it is undone.
    said: String,
    left: Stamp,
}

pub(crate) struct MassesIndex {
    store: Entity<MassesStore>,
    library: Entity<LibraryStore>,
    overlays: OverlayHost,
    clock: Rc<dyn Clock>,
    pub(crate) search: FieldState,
    language_select: SelectionState,
    choir_select: SelectionState,
    language: Option<&'static str>,
    choir: Option<Option<ChoirId>>,
    /// The groups the operator has folded or unfolded.
    folded: HashMap<(Tab, Key), bool>,
    focus: HashMap<Key, FocusHandle>,
    /// Where focus goes when no row is left.
    page_focus: FocusHandle,
    /// The rows to focus, first choice first, once a frame draws them.
    pending_focus: Option<Vec<Key>>,
    /// The list last drawn and its rows, top to bottom.
    tab: Tab,
    order: Vec<Key>,
    /// The date the lists are drawn for.
    today: Option<CivilDate>,
    pub(crate) scroll: Scroll,
    /// The row the page last scrolled into view.
    revealed: Rc<Cell<Option<Key>>>,
    /// Redraws at midnight; it ends with the page.
    _midnight: Task<()>,
    _subscriptions: [Subscription; 3],
}

/// Redraws the page each time the date changes, for as long as it lives.
fn watch_midnight(cx: &mut Context<MassesIndex>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            let wait = this.read_with(cx, |this, _| clock::until_midnight(this.clock.now()));
            let Ok(wait) = wait else { return };
            cx.background_executor().timer(wait).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
    })
}

/// The rows to try once `gone` have left `order`: the one after them, then the
/// one before. One plan stays within its group when it can.
fn beside(order: &[Key], gone: &[Key]) -> Vec<Key> {
    let left = |key: &Key| gone.contains(key);
    let first = order.iter().position(left);
    let last = order.iter().rposition(left);
    let after = last.and_then(|at| order.get(at + 1)).copied();
    let before = first
        .and_then(|at| at.checked_sub(1))
        .and_then(|at| order.get(at))
        .copied();
    let one_plan = matches!(gone, [Key::Plan(_)]);
    if one_plan && !matches!(after, Some(Key::Plan(_))) {
        before.into_iter().chain(after).collect()
    } else {
        after.into_iter().chain(before).collect()
    }
}

impl MassesIndex {
    /// The lists over `source`, loading once `library` has opened the parish
    /// database.
    pub(crate) fn new(
        source: Rc<dyn MassesSource>,
        clock: Rc<dyn Clock>,
        library: &Entity<LibraryStore>,
        overlays: OverlayHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = cx.new(|cx| MassesStore::new(source, library, cx));
        let search = FieldState::new(window, cx);
        let weak = cx.weak_entity();
        let typed = search.subscribe(cx, move |_, cx| {
            let _ = weak.update(cx, |_, cx| cx.notify());
        });
        let subscriptions = [
            cx.observe(&store, |_, _, cx| cx.notify()),
            typed,
            // The date is looked at again when Ordo gets focus.
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    cx.notify();
                }
            }),
        ];
        let select = |all: &'static str, cx: &mut App| {
            SelectionState::new(vec![Choice::new(all)], Some(0), cx)
        };
        let today = clock::today(clock.now());
        Self {
            store,
            library: library.clone(),
            overlays,
            clock,
            search,
            language_select: select("All languages", cx),
            choir_select: select("All choirs", cx),
            language: None,
            choir: None,
            folded: HashMap::new(),
            focus: HashMap::new(),
            page_focus: cx.focus_handle(),
            pending_focus: None,
            tab: Tab::Upcoming,
            order: Vec::new(),
            today,
            scroll: Scroll::new(),
            revealed: Rc::default(),
            _midnight: watch_midnight(cx),
            _subscriptions: subscriptions,
        }
    }

    /// The page of `tab` that the shell hosts under the Masses header.
    pub(crate) fn render_page(
        &mut self,
        tab: Tab,
        open_templates: OpenTemplates,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.check_date(window, cx);
        self.tab = tab;
        view::render(self, tab, open_templates, environment, gutter, window, cx)
    }

    /// Takes today's date again. A focused row may move to History with it.
    fn check_date(&mut self, window: &Window, cx: &App) {
        let today = clock::today(self.clock.now());
        if today == self.today {
            return;
        }
        self.today = today;
        let held = self.order.iter().find(|key| {
            let handle = self.focus.get(key);
            handle.is_some_and(|handle| handle.contains_focused(window, cx))
        });
        if let Some(held) = held.copied() {
            let mut wanted = vec![held];
            wanted.extend(beside(&self.order, &[held]));
            self.pending_focus = Some(wanted);
        }
    }

    fn choirs(&self, cx: &App) -> Choirs {
        let library = self.library.read(cx).library();
        let choirs = library.choirs();
        choirs
            .map(|choir| (choir.id(), choir.name().to_owned()))
            .collect()
    }

    /// What narrows the list of `tab`. Archive has the search alone.
    fn filters(&self, tab: Tab, cx: &App) -> Filters {
        let filtered = tab != Tab::Archive;
        Filters {
            query: self.search.value(cx).to_string(),
            language: self.language.filter(|_| filtered),
            choir: self.choir.filter(|_| filtered),
        }
    }

    /// What the two filters offer.
    fn choices(&self, cx: &App) -> (Vec<&'static str>, Vec<(Option<ChoirId>, String)>) {
        let records = self.store.read(cx).records();
        match self.today {
            Some(today) => model::choices(records, today, &self.choirs(cx)),
            None => (Vec::new(), Vec::new()),
        }
    }

    /// The groups of `tab` as they show now.
    fn groups(&self, tab: Tab, cx: &App) -> Vec<Group> {
        let records = self.store.read(cx).records();
        let (filters, choirs) = (self.filters(tab, cx), self.choirs(cx));
        match self.today {
            Some(today) => model::groups(records, tab, today, &filters, &choirs),
            None => Vec::new(),
        }
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.set_value("", window, cx);
        self.language = None;
        self.choir = None;
        // **Clear** goes away with what it cleared.
        self.search.focus(window, cx);
        cx.notify();
    }

    fn is_folded(&self, tab: Tab, group: &Group) -> bool {
        let chosen = self.folded.get(&(tab, group.key)).copied();
        chosen.unwrap_or(!group.open_by_default)
    }

    fn set_folded(&mut self, tab: Tab, key: Key, folded: bool, cx: &mut Context<Self>) {
        self.folded.insert((tab, key), folded);
        cx.notify();
    }

    /// Folds the group of a Celebration in Upcoming, for the shell's tests.
    #[cfg(test)]
    pub(crate) fn fold_celebration(&mut self, id: CelebrationId, cx: &mut Context<Self>) {
        self.set_folded(Tab::Upcoming, Key::Celebration(id), true, cx);
    }

    /// Whether any group has been folded, for the shell's tests.
    #[cfg(test)]
    pub(crate) fn any_folded(&self) -> bool {
        self.folded.values().any(|folded| *folded)
    }

    /// The rows the keyboard can reach, top to bottom.
    fn visible(&self, tab: Tab, groups: &[Group]) -> Vec<Key> {
        let mut order = Vec::new();
        for group in groups {
            order.push(group.key);
            if !self.is_folded(tab, group) {
                order.extend(group.rows.iter().map(|row| row.key));
            }
        }
        order
    }

    fn row_focus(&mut self, key: Key, cx: &mut App) -> FocusHandle {
        self.focus
            .entry(key)
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    fn focus_on(&mut self, wanted: Vec<Key>, cx: &mut Context<Self>) {
        self.pending_focus = Some(wanted);
        cx.notify();
    }

    /// Moves focus where the last action asked: the first wanted row that
    /// shows, or the group of a folded one, or else the first row.
    fn settle_focus(&mut self, groups: &[Group], window: &mut Window, cx: &mut Context<Self>) {
        // A row behind an open surface must not take the keyboard from it.
        if self.overlays.depth(cx) > 0 {
            return;
        }
        let Some(wanted) = self.pending_focus.take() else {
            return;
        };
        // A row asked for again is brought back into view again.
        self.revealed.set(None);
        let shown = wanted.iter().find_map(|key| {
            if self.order.contains(key) {
                return Some(*key);
            }
            let holds = |group: &&Group| group.rows.iter().any(|row| row.key == *key);
            groups.iter().find(holds).map(|group| group.key)
        });
        let handle = match shown.or_else(|| self.order.first().copied()) {
            Some(key) => self.row_focus(key, cx),
            None => self.page_focus.clone(),
        };
        // The row is drawn by this very render, so focus moves after it.
        window
            .spawn(cx, async move |cx| {
                cx.update(|window, cx| handle.focus(window, cx)).ok();
            })
            .detach();
    }

    /// A key pressed on the row itself; whether it was used.
    fn key_down(
        &mut self,
        key: Key,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(at) = self.order.iter().position(|row| *row == key) else {
            return false;
        };
        let group = !matches!(key, Key::Plan(_));
        let folded = self.folded.get(&(self.tab, key)).copied();
        let to = match (name, group) {
            ("up", _) => at.checked_sub(1),
            ("down", _) => Some(at + 1),
            ("left", false) => {
                let above = self.order.get(..at).unwrap_or_default();
                above.iter().rposition(|row| !matches!(row, Key::Plan(_)))
            }
            ("left" | "right", true) => {
                self.set_folded(self.tab, key, name == "left", cx);
                return true;
            }
            ("enter" | "space", true) => {
                // A group not yet chosen is folded when no row follows it.
                let rows = self.order.get(at + 1);
                let open = folded.map_or(matches!(rows, Some(Key::Plan(_))), |folded| !folded);
                self.set_folded(self.tab, key, open, cx);
                return true;
            }
            _ => return false,
        };
        let Some(to) = to.and_then(|to| self.order.get(to)).copied() else {
            return false;
        };
        self.row_focus(to, cx).focus(window, cx);
        cx.notify();
        true
    }

    /// Runs a menu's entry.
    fn act(&mut self, key: Key, action: RowAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(record) = key.record() else { return };
        let groups = self.groups(self.tab, cx);
        let group = groups.iter().find(|group| group.key == key);
        let row = groups.iter().flat_map(|group| &group.rows);
        let row = row.into_iter().find(|row| row.key == key);
        let (name, gone) = match (group, row) {
            (Some(group), _) => {
                let rows = group.rows.iter().map(|row| row.key);
                (group.name.clone(), rows.chain([key]).collect())
            }
            (None, Some(row)) => (row.name.clone(), vec![key]),
            (None, None) => return,
        };
        let then = beside(&self.order, &gone);
        let mut restored = format!("Restored {name}.");
        if row.is_some_and(|row| row.held) {
            restored.push_str(" It stays in Archive while its Celebration is archived.");
        }
        match action {
            RowAction::Archive => {
                let count = group.map_or(0, |group| group.count);
                let done = match (count, group) {
                    (0, _) => format!("Archived {name}."),
                    (_, Some(group)) => {
                        format!("Archived {name} and its {}.", group.count_text())
                    }
                    (_, None) => format!("Archived {name}."),
                };
                let undo = Some((Write::Restore(record), restored));
                let write = Write::Archive(record);
                self.run(write, record, done, then, undo, None, window, cx);
            }
            RowAction::Restore => {
                let undo = Some((Write::Archive(record), format!("Archived {name}.")));
                let write = Write::Restore(record);
                self.run(write, record, restored, then, undo, None, window, cx);
            }
            RowAction::Delete => self.ask_delete(record, name, then, window, cx),
        }
    }

    /// Writes, then says `done`, offering `undo`, and focuses `then`; or says
    /// why not and focuses the row of `record`.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        write: Write,
        record: PlanRecord,
        done: String,
        then: Vec<Key>,
        undo: Option<(Write, String)>,
        unchanged: Option<Stamp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unchanged = unchanged.map(|stamp| (record, stamp));
        let task = self
            .store
            .update(cx, |store, cx| store.write(write, unchanged, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| match outcome {
                Ok(()) => {
                    let mut toast = Toast::confirmation(done);
                    let left = this.store.read(cx).records().stamp(record);
                    if let (Some((write, said)), Some(left)) = (undo, left) {
                        let undo = Undo {
                            record,
                            write,
                            said,
                            left,
                        };
                        let weak = cx.weak_entity();
                        toast = toast.undo("Undo", move |window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.undo(undo.clone(), window, cx);
                            });
                        });
                    }
                    this.overlays.notify(toast, cx);
                    this.focus_on(then, cx);
                }
                Err(message) => {
                    let failure = match message.as_ref() {
                        CHANGED => CHANGED.to_owned(),
                        _ => format!("Couldn\u{2019}t save. {message}"),
                    };
                    this.overlays.notify(Toast::failure(failure), cx);
                    this.focus_on(vec![Key::of(record)], cx);
                }
            });
        })
        .detach();
    }

    /// Takes a change back, unless the record has changed since. Offers no
    /// further Undo.
    fn undo(&mut self, undo: Undo, window: &mut Window, cx: &mut Context<Self>) {
        let Undo {
            record,
            write,
            said,
            left,
        } = undo;
        let back = vec![Key::of(record)];
        self.run(write, record, said, back, None, Some(left), window, cx);
    }
}
