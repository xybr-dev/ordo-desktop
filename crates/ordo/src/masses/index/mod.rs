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
use model::{Choirs, Filters, Group, Key, Listing, RowAction};
pub(crate) use store::MassesSource;
use store::{MassesStore, Stamp, State, UNREADABLE, Write};
pub(crate) use view::OpenTemplates;

/// Said after a restore that leaves the plan in Archive.
const HELD: &str = " It stays in Archive because its Celebration is archived.";

/// The write that takes a change back, while the record is as it was left.
#[derive(Clone)]
struct Undo {
    write: Write,
    /// What the record is called.
    name: String,
    /// What is said once it is undone.
    said: String,
    /// `None` when the record could not be read after the change.
    left: Option<Stamp>,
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
    /// Whether that list is still on screen.
    on_screen: bool,
    /// The one row Tab stops at.
    current: Option<Key>,
    /// The date the lists are drawn for.
    today: Option<CivilDate>,
    /// Upcoming, History and Archive, each scrolled on its own.
    scrolls: [Scroll; 3],
    /// The row the page last scrolled into view.
    revealed: Rc<Cell<Option<Key>>>,
    /// Redraws at midnight; it ends with the page.
    _midnight: Task<()>,
    _subscriptions: [Subscription; 2],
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
        let subscriptions = [cx.observe(&store, |_, _, cx| cx.notify()), typed];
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
            on_screen: false,
            current: None,
            today,
            scrolls: [Scroll::new(), Scroll::new(), Scroll::new()],
            revealed: Rc::default(),
            _midnight: watch_midnight(cx),
            _subscriptions: subscriptions,
        }
    }

    /// The page of `tab` that the shell hosts under the Masses header. The
    /// date is looked at on every draw, and the window is drawn again when
    /// Ordo gets focus.
    pub(crate) fn render_page(
        &mut self,
        tab: Tab,
        open_templates: OpenTemplates,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.tab != tab {
            // A row asked for on one list is not taken on another.
            self.pending_focus = None;
            self.revealed.set(None);
        }
        self.check_date(window, cx);
        self.tab = tab;
        self.on_screen = true;
        view::render(self, tab, open_templates, environment, gutter, window, cx)
    }

    /// Told by the shell that no list is on screen, so that nothing takes
    /// focus or opens over the page that is.
    pub(crate) fn hide(&mut self) {
        self.on_screen = false;
        self.pending_focus = None;
    }

    /// Where the list on show is scrolled.
    pub(crate) fn scroll(&self) -> &Scroll {
        let [upcoming, history, archive] = &self.scrolls;
        match self.tab {
            Tab::Upcoming => upcoming,
            Tab::History => history,
            Tab::Archive => archive,
        }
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

    /// What the records say today, worked out once until it changes.
    fn listing(&self, cx: &App) -> Option<Rc<Listing>> {
        let records = self.store.read(cx).records();
        let today = self.today?;
        Some(model::listing(records, today, self.choirs(cx)))
    }

    /// What the two filters offer.
    fn choices(&self, cx: &App) -> (Vec<&'static str>, Vec<(Option<ChoirId>, String)>) {
        let records = self.store.read(cx).records();
        let listing = self.listing(cx);
        listing.map_or_else(Default::default, |listing| {
            model::choices(records, &listing)
        })
    }

    /// The groups of `tab` as they show now.
    fn groups(&self, tab: Tab, cx: &App) -> Vec<Group> {
        let records = self.store.read(cx).records();
        let filters = self.filters(tab, cx);
        let listing = self.listing(cx);
        listing.map_or_else(Vec::new, |listing| {
            model::groups(records, &listing, tab, &filters)
        })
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
        let stop = self.current == Some(key);
        let handle = self.focus.entry(key).or_insert_with(|| cx.focus_handle());
        *handle = handle.clone().tab_stop(stop);
        handle.clone()
    }

    /// Makes the row holding the keyboard the list's one Tab stop, else keeps
    /// the last one, else takes the first.
    fn rove(&mut self, window: &Window, cx: &App) {
        let held = self.order.iter().find(|key| {
            let handle = self.focus.get(key);
            handle.is_some_and(|handle| handle.contains_focused(window, cx))
        });
        let last = self.current.filter(|key| self.order.contains(key));
        let first = self.order.first().copied();
        self.current = held.copied().or(last).or(first);
    }

    /// Asks for focus on a row of `tab`, unless another page shows by now.
    fn focus_on(&mut self, tab: Tab, wanted: Vec<Key>, cx: &mut Context<Self>) {
        if self.on_screen && self.tab == tab {
            self.pending_focus = Some(wanted);
        }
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
            Some(key) => {
                self.current = Some(key);
                self.row_focus(key, cx)
            }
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
                let groups = self.groups(self.tab, cx);
                let Some(group) = groups.iter().find(|group| group.key == key) else {
                    return false;
                };
                let folded = self.is_folded(self.tab, group);
                self.set_folded(self.tab, key, !folded, cx);
                return true;
            }
            _ => return false,
        };
        let Some(to) = to.and_then(|to| self.order.get(to)).copied() else {
            return false;
        };
        self.current = Some(to);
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
        // A plan restored under an archived Celebration stays where it is.
        let held = self.store.read(cx).records().held(record);
        let then = match held && action == RowAction::Restore {
            true => vec![key],
            false => beside(&self.order, &gone),
        };
        match action {
            RowAction::Archive => {
                let done = match group.filter(|group| group.count > 0) {
                    Some(group) => format!("Archived {name} and its {}.", group.count_text()),
                    None => format!("Archived {name}."),
                };
                let undo = Some((Write::Restore(record), format!("Restored {name}.")));
                let write = Write::Archive(record);
                self.run(write, name, done, then, undo, None, window, cx);
            }
            RowAction::Restore => {
                let done = format!("Restored {name}.");
                let undo = Some((Write::Archive(record), format!("Archived {name}.")));
                let write = Write::Restore(record);
                self.run(write, name, done, then, undo, None, window, cx);
            }
            RowAction::Delete => self.ask_delete(record, name, then, window, cx),
        }
    }

    /// Writes, then says `done`, offering `undo`, and focuses `then`; or says
    /// why not and focuses the row written to. With `unchanged` it is an
    /// Undo.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        write: Write,
        name: String,
        mut done: String,
        then: Vec<Key>,
        undo: Option<(Write, String)>,
        unchanged: Option<Stamp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (record, tab) = (write.record(), self.tab);
        let undoing = unchanged.is_some();
        let unchanged = unchanged.map(|stamp| (record, stamp));
        let task = self
            .store
            .update(cx, |store, cx| store.write(write, unchanged, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| match outcome {
                Ok(()) => {
                    let store = this.store.read(cx);
                    let records = store.records();
                    if matches!(write, Write::Restore(_)) && records.held(record) {
                        done.push_str(HELD);
                    }
                    // What was read before the change tells nothing about it.
                    let read = *store.state() == State::Ready;
                    let left = read.then(|| records.stamp(record)).flatten();
                    let mut toast = Toast::confirmation(done);
                    if let Some((write, said)) = undo {
                        let undo = Undo {
                            write,
                            name,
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
                    this.focus_on(tab, then, cx);
                }
                Err(message) => {
                    let failed = match undoing {
                        true => format!("Nothing was undone to {name}. {message}"),
                        false => format!("Couldn\u{2019}t save {name}. {message}"),
                    };
                    this.overlays.notify(Toast::failure(failed), cx);
                    this.focus_on(tab, vec![Key::of(record)], cx);
                }
            });
        })
        .detach();
    }

    /// Takes a change back, unless the record has changed since. Offers no
    /// further Undo.
    fn undo(&mut self, undo: Undo, window: &mut Window, cx: &mut Context<Self>) {
        let Undo {
            write,
            name,
            said,
            left,
        } = undo;
        let Some(left) = left else {
            let failed = format!("Nothing was undone to {name}. {UNREADABLE}");
            self.overlays.notify(Toast::failure(failed), cx);
            return;
        };
        let back = vec![Key::of(write.record())];
        self.run(write, name, said, back, None, Some(left), window, cx);
    }
}
