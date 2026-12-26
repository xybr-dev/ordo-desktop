//! Masses → Upcoming, History and Archive (Decisions 37, 83 and 85).
//!
//! One [`MassesIndex`] lives as long as the shell. The shell picks the list;
//! everything inside the page is decided here. What is typed to make or change
//! a record is in `forms`; the shell's **New Celebration** and `model`'s menus
//! are the ways in. A row opens the page of its Mass, drawn by `plan`.

mod clock;
mod delete;
mod forms;
pub(in crate::masses) mod model;
mod plan;
mod standing;
pub(in crate::masses) mod store;
#[cfg(test)]
mod tests;
mod view;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

use domain::{
    civil::CivilDate,
    identity::{
        ArrangementId, CelebrationId, ChoirId, GeneralPresentationId, HistorySessionId, MassItemId,
        MassPlanId, ResponseEntryId, RevisionId, SectionId, SongId,
    },
    mass_planning::{CelebrationDetails, CuePlace, LinkedEntry, PlanRecord},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, IntoElement as _,
    ParentElement as _, SharedString, Styled as _, Subscription, Task, Window, div, prelude::*, px,
};
use storage::MadeInStep;
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        field::FieldState,
        selection::{Choice, SelectionState},
    },
    scroll::Scroll,
    tokens,
};

pub(crate) use crate::masses::theme_chooser::ThemeVisit;
use crate::{
    edit_session::NavigationGuard,
    library::{
        general_presentations::editor::Slot as SlideText,
        responses_prayers::editor::Slot as EntryText,
    },
    masses::{
        details::{MassDetails, SharedChange},
        editing::StructureEditor as _,
        leaving::LeaveGuard as _,
        planner::Planner,
        readiness::{ReadinessEvent, ReadinessStore},
        theme_chooser::{self, ThemeChooser},
    },
    songs::{LibraryEvent, LibraryStore, store::fresh_entity},
};
pub(crate) use clock::{Clock, SystemClock};
pub(crate) use forms::Then;
use forms::{
    AddMassForm, Before, CelebrationForm, Form, ReuseForm, Surface,
    summary::{self, Summary},
};
pub(in crate::masses) use forms::{both_clocks, in_the_morning};
pub(crate) use model::Tab;
use model::{Choirs, Filters, Group, Key, Listing, RowAction};
use plan::OpenPlan;
pub(crate) use plan::back_gestures;
use standing::Standing;
pub(crate) use store::MassesSource;
use store::{MassesStore, Stamp, State, UNREADABLE, Write, refusal, undo_refusal};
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

/// What an item of a Mass presents, to be shown in the Library.
#[derive(Clone, Copy)]
pub(crate) enum LibraryPlace {
    /// A Response, Prayer or General Presentation.
    Entry(LinkedEntry),
    Song(SongId),
    /// The Lyrics of an Arrangement at a section, on this Slide of it.
    Lyrics(ArrangementId, SectionId, usize),
    /// A text of a Response or Prayer.
    Response(ResponseEntryId, EntryText),
    /// A text of a General Presentation.
    Slide(GeneralPresentationId, SlideText),
}

/// An item of a Mass to come back to, with the Cue that was selected and its
/// position.
type WayBack = (MassPlanId, MassItemId, Option<(CuePlace, usize)>);

/// What the page asks of the shell.
pub(crate) enum MassesEvent {
    /// Show this list.
    Show(Tab),
    /// The page of a Mass took the place of the list.
    Opened,
    /// The list is back.
    Closed,
    /// Show this in the Library, asked for by this item of the open Mass.
    OpenEntry(LibraryPlace, MassItemId),
    /// Open the Theme Editor from the Mass Theme chooser.
    EditTheme(ThemeVisit),
}

impl EventEmitter<MassesEvent> for MassesIndex {}

pub(crate) struct MassesIndex {
    store: Entity<MassesStore>,
    library: Entity<LibraryStore>,
    overlays: OverlayHost,
    clock: Rc<dyn Clock>,
    pub(crate) search: FieldState,
    language_select: SelectionState,
    choir_select: SelectionState,
    ready_select: SelectionState,
    /// The Readiness filter of Upcoming: `Some(true)` for **Ready**.
    ready: Option<bool>,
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
    /// The rows the last step made, or the one last left, shown as selected
    /// until the next step.
    selected: HashSet<Key>,
    /// The form last opened; it says itself whether it still is.
    form: Option<Form>,
    /// A Presenter is up, so nothing here opens or takes the keyboard.
    presenting: bool,
    /// The date the lists are drawn for.
    today: Option<CivilDate>,
    /// Upcoming, History and Archive, each scrolled on its own.
    scrolls: [Scroll; 3],
    /// The row the page last scrolled into view.
    revealed: Rc<Cell<Option<Key>>>,
    /// The page of the Mass that is open, over the list.
    opened: Option<OpenPlan>,
    /// Where **Open in Library** was pressed, to come back to.
    return_to: Option<WayBack>,
    /// The Mass Theme chooser that was left for the Theme Editor, until it is
    /// up again.
    theme_visit: Option<ThemeVisit>,
    /// The page's **Back** button.
    plan_back: FocusHandle,
    /// The shell's, asked for the plans on screen.
    readiness: Entity<ReadinessStore>,
    /// The plans whose rows are on screen, as the frame finds them.
    seen: Rc<RefCell<Vec<MassPlanId>>>,
    /// The plans last asked for, those on screen first.
    asked: Rc<RefCell<Vec<MassPlanId>>>,
    /// The read of the records that readiness was last told of.
    reads: u64,
    /// The open planner's save that a way out, or **Present**, is waiting on.
    departing: Option<Task<()>>,
    /// Takes a change to a Celebration back, also once its page is left.
    undoing: Option<Task<()>>,
    /// Redraws at midnight; it ends with the page.
    _midnight: Task<()>,
    _subscriptions: [Subscription; 4],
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
        readiness: &Entity<ReadinessStore>,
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
        let records = cx.observe(&store, |this, store, cx| {
            let reads = store.read(cx).reads();
            if std::mem::replace(&mut this.reads, reads) != reads {
                this.refresh_readiness(cx);
            }
            cx.notify();
        });
        // Off screen, coming back reads again.
        let saved = cx.subscribe(library, |this, _, _: &LibraryEvent, cx| {
            if this.on_screen {
                this.refresh_readiness(cx);
            }
        });
        let answered = cx.subscribe(readiness, |this, _, event: &ReadinessEvent, cx| {
            let ReadinessEvent::Changed(plan) = *event;
            if this.asked.borrow().contains(&plan) {
                cx.notify();
            }
        });
        let subscriptions = [records, typed, saved, answered];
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
            ready_select: select("Any readiness", cx),
            ready: None,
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
            selected: HashSet::new(),
            form: None,
            presenting: false,
            today,
            scrolls: [Scroll::new(), Scroll::new(), Scroll::new()],
            revealed: Rc::default(),
            opened: None,
            return_to: None,
            theme_visit: None,
            plan_back: cx.focus_handle().tab_stop(true),
            readiness: readiness.clone(),
            seen: Rc::default(),
            asked: Rc::default(),
            reads: 0,
            departing: None,
            undoing: None,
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
        // What was saved on another screen is read again on the way back.
        if !std::mem::replace(&mut self.on_screen, true) {
            self.refresh_readiness(cx);
        }
        view::render(self, tab, open_templates, environment, gutter, window, cx)
    }

    /// Reads again for readiness, once there is a database to read.
    fn refresh_readiness(&self, cx: &mut Context<Self>) {
        if *self.store.read(cx).state() == State::Ready {
            self.readiness.update(cx, |store, cx| store.refresh(cx));
        }
    }

    /// What is known of one plan's readiness now.
    fn standing(&self, plan: MassPlanId, cx: &App) -> Standing {
        let store = self.readiness.read(cx);
        Standing::of(store.answer(plan), store.gave_up(plan))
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
        model::choirs(self.library.read(cx).library())
    }

    /// What narrows the list of `tab`. Archive has the search alone.
    fn filters(&self, tab: Tab, cx: &App) -> Filters {
        let filtered = tab != Tab::Archive;
        Filters {
            query: self.search.value(cx).to_string(),
            language: self.language.filter(|_| filtered),
            choir: self.choir.filter(|_| filtered),
            ready: self.ready.filter(|_| tab == Tab::Upcoming),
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
            let standing = |plan| self.standing(plan, cx);
            model::groups(records, &listing, &standing, tab, &filters)
        })
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.set_value("", window, cx);
        self.language = None;
        self.choir = None;
        self.ready = None;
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
        if let (Key::Plan(plan), "enter") = (key, name) {
            self.open_plan(plan, cx);
            return true;
        }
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
        self.selected.clear();
        // Deferred, so the menu has given the keyboard back first.
        if let (Key::Plan(plan), RowAction::Open) = (key, action) {
            cx.defer_in(window, move |this, _, cx| this.open_plan(plan, cx));
            return;
        }
        if let Key::Plan(plan) = key
            && matches!(action, RowAction::Reuse | RowAction::Duplicate)
        {
            let records = self.store.read(cx).records();
            let Ok(of) = records.plans.plan(plan).map(|plan| plan.celebration()) else {
                return;
            };
            cx.defer_in(window, move |this, window, cx| match action {
                RowAction::Duplicate => this.add_mass(of, Some(plan), window, cx),
                _ => this.reuse(of, Some(plan), window, cx),
            });
            return;
        }
        if let Key::Celebration(id) = key {
            match action {
                RowAction::AddMass => {
                    cx.defer_in(window, move |this, window, cx| {
                        this.add_mass(id, None, window, cx)
                    });
                    return;
                }
                RowAction::Reuse => {
                    cx.defer_in(window, move |this, window, cx| {
                        this.reuse(id, None, window, cx);
                    });
                    return;
                }
                RowAction::EditDetails => {
                    cx.defer_in(window, move |this, window, cx| {
                        this.edit_details(id, window, cx);
                    });
                    return;
                }
                _ => {}
            }
        }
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
            // Opened above, each for its own kind of row.
            RowAction::Open
            | RowAction::AddMass
            | RowAction::EditDetails
            | RowAction::Reuse
            | RowAction::Duplicate => {}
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

    /// Whether a surface may be opened over the lists now.
    fn clear(&self, cx: &App) -> bool {
        !self.presenting && self.overlays.depth(cx) == 0 && self.blocked(cx).is_none()
    }

    /// Why no form can be opened over the lists yet.
    pub(crate) fn blocked(&self, cx: &App) -> Option<SharedString> {
        self.store.read(cx).blocked()
    }

    /// Whether the lists have not been read yet.
    pub(crate) fn loading(&self, cx: &App) -> bool {
        matches!(self.store.read(cx).state(), State::Loading)
    }

    /// Reads everything again, after a change made outside the lists such as
    /// new Parish defaults.
    pub(crate) fn read_again(&mut self, cx: &mut Context<Self>) {
        if self.store.read(cx).can_retry(cx) {
            self.store.update(cx, |store, cx| store.reload(cx));
        }
    }

    /// The Presider and location an open **Add Mass** form holds, for tests.
    #[cfg(test)]
    pub(crate) fn add_mass_names(&self, cx: &App) -> Option<(String, String)> {
        match &self.form {
            Some(Form::AddMass(form)) => Some(form.read(cx).names_shown(cx)),
            _ => None,
        }
    }

    /// Told by the shell that a Presenter opened or closed.
    pub(crate) fn set_presenting(&mut self, presenting: bool) {
        self.presenting = presenting;
        // A recovered Presenter arrives unasked: what waited on a save, to
        // leave or to present, must not happen behind it.
        if presenting {
            self.give_up_leaving();
        }
    }

    /// Opens **New Celebration**, or says why it can't yet.
    pub(crate) fn new_celebration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(why) = self.blocked(cx) {
            self.overlays.notify(Toast::confirmation(why), cx);
            return;
        }
        self.open_celebration(None, window, cx);
    }

    /// Opens **Edit details** of a Celebration.
    pub(super) fn edit_details(
        &mut self,
        id: CelebrationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let records = self.store.read(cx).records();
        let Ok(found) = records.plans.celebration(id) else {
            return;
        };
        let before = Before {
            id,
            revision: found.revision(),
            details: found.details().clone(),
        };
        self.open_celebration(Some(before), window, cx);
    }

    fn open_celebration(
        &mut self,
        editing: Option<Before>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.clear(cx) {
            return;
        }
        let form = CelebrationForm::open(
            cx.weak_entity(),
            self.store.clone(),
            Surface::new(self.overlays.clone()),
            editing,
            clock::today(self.clock.now()),
            window,
            cx,
        );
        self.form = Some(Form::Celebration(form));
    }

    /// Opens **Reuse for another Celebration** for the plans of `id`.
    fn reuse(
        &mut self,
        id: CelebrationId,
        only: Option<MassPlanId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.clear(cx) {
            return;
        }
        let Some(today) = clock::today(self.clock.now()) else {
            return;
        };
        self.selected.clear();
        let form = ReuseForm::open(
            cx.weak_entity(),
            self.store.clone(),
            &self.library,
            Surface::new(self.overlays.clone()),
            id,
            only,
            today,
            window,
            cx,
        );
        self.form = form.map(Form::Reuse);
    }

    /// Opens **Add Mass** for a Celebration, duplicating `duplicated` when
    /// given.
    fn add_mass(
        &mut self,
        id: CelebrationId,
        duplicated: Option<MassPlanId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.clear(cx) {
            return;
        }
        let Some(today) = clock::today(self.clock.now()) else {
            return;
        };
        self.selected.clear();
        let form = AddMassForm::open(
            cx.weak_entity(),
            self.store.clone(),
            &self.library,
            Surface::new(self.overlays.clone()),
            id,
            duplicated,
            today,
            window,
            cx,
        );
        self.form = form.map(Form::AddMass);
    }

    /// What closing Ordo or leaving Masses would lose, if anything.
    pub(crate) fn unsaved_form(&self, cx: &App) -> Option<String> {
        let chooser = self
            .planner()
            .and_then(|held| held.read(cx).theme_chooser.as_ref());
        let details = self
            .planner()
            .and_then(|held| held.read(cx).details_slideover.as_ref());
        let form = self.form.as_ref().and_then(|form| form.unsaved(cx));
        form.or_else(|| chooser?.read(cx).unsaved())
            .or_else(|| details?.read(cx).unsaved(cx))
            .or_else(|| self.theme_visit.as_ref()?.unsaved())
    }

    /// Whether a choice staged before the Theme Editor was opened stands in the
    /// way of leaving it. It then asks, and runs `then` if the operator lets the
    /// choice go.
    pub(crate) fn keep_staged_theme(
        &mut self,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let staged = self.theme_visit.as_ref().and_then(ThemeVisit::unsaved);
        let Some(said) = staged else {
            return false;
        };
        let index = cx.weak_entity();
        let discard: Then = Rc::new(move |window, cx| {
            let _ = index.update(cx, |index, _| {
                if let Some(visit) = &mut index.theme_visit {
                    visit.drop_staged();
                }
            });
            then(window, cx);
        });
        theme_chooser::ask_discard(&self.overlays, said, discard, window, cx);
        true
    }

    /// Whether a form with something typed stands in the way. It then asks,
    /// and runs `then` if the operator lets it go. An untouched form is closed.
    pub(crate) fn keep_form(
        &mut self,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let planner = self.planner();
        let chooser = planner.and_then(|planner| planner.read(cx).theme_chooser.clone());
        if let Some(chooser) = chooser {
            return ThemeChooser::keep(&chooser, then, window, cx);
        }
        let planner = self.planner();
        let details = planner.and_then(|planner| planner.read(cx).details_slideover.clone());
        if let Some(details) = details {
            return MassDetails::keep(&details, then, window, cx);
        }
        let Some(form) = self.form.clone() else {
            return false;
        };
        let surface = form.surface(cx);
        if !surface.is_open() {
            return false;
        }
        // A save in flight keeps its form, which may yet have to say no.
        if form.is_saving(cx) {
            return true;
        }
        match form.unsaved(cx) {
            Some(unsaved) => {
                surface.ask_discard(unsaved, Some(then), window, cx);
                true
            }
            None => {
                surface.close(window, cx);
                false
            }
        }
    }

    /// Shows what a save made: its list, its group open and the first of its
    /// rows focused.
    fn show(
        &mut self,
        keys: &[Key],
        celebration: CelebrationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(today) = self.today else { return };
        let grouped = self.store.read(cx).records().plans.grouped(today);
        let mut history = grouped.history.iter();
        let past = history.any(|group| group.celebration == celebration);
        let tab = if past { Tab::History } else { Tab::Upcoming };
        self.revealed.set(None);
        self.tab = tab;
        self.folded
            .insert((tab, Key::Celebration(celebration)), false);
        let groups = self.groups(tab, cx);
        let shown = |key: &Key| {
            let holds =
                |group: &Group| group.key == *key || group.rows.iter().any(|row| row.key == *key);
            groups.iter().any(holds)
        };
        // A Mass not yet known to be ready may turn out not to be.
        let may_hide = keys.iter().any(|key| match (key, self.ready) {
            (Key::Plan(plan), Some(true)) => self.standing(*plan, cx) != Standing::Ready,
            (Key::Plan(plan), Some(false)) => self.standing(*plan, cx) == Standing::Ready,
            _ => false,
        });
        // What the search or a filter hides is not left hidden.
        if may_hide || !keys.iter().all(shown) {
            self.search.set_value("", window, cx);
            self.language = None;
            self.choir = None;
            self.ready = None;
        }
        let mut wanted = keys.to_vec();
        wanted.push(Key::Celebration(celebration));
        self.pending_focus = Some(wanted);
        cx.emit(MassesEvent::Show(tab));
        cx.notify();
    }

    /// Says a Celebration is saved. `show` is whether the form was still open.
    fn celebration_saved(
        &mut self,
        id: CelebrationId,
        said: String,
        show: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Changed from the page of one of its Masses, that page stays.
        if show && self.opened.is_none() {
            self.show(&[Key::Celebration(id)], id, window, cx);
        }
        self.say(Toast::confirmation(said), cx);
    }

    /// Lets Ctrl+Z on the open page of a Mass take back what `revision` changed
    /// in its Celebration.
    fn celebration_changed(
        &mut self,
        id: CelebrationId,
        revision: RevisionId,
        before: CelebrationDetails,
        cx: &mut Context<Self>,
    ) {
        if let Some(planner) = self.planner() {
            planner.update(cx, |planner, cx| {
                planner.keep_shared_change(id, revision, before, cx);
            });
        }
    }

    /// Takes `change` back as a new revision, and says how that went whether or
    /// not `planner` is still open.
    fn undo_shared(
        &mut self,
        planner: &Entity<Planner>,
        change: &SharedChange,
        cx: &mut Context<Self>,
    ) {
        let (id, parent) = (change.celebration, change.revision);
        let (before, title) = (change.before.clone(), change.before.title.clone());
        let change = change.clone();
        let session = HistorySessionId::from_entity(fresh_entity());
        let saved = self.store.update(cx, |store, cx| {
            store.submit(
                move |source| async move {
                    let saved = source.save_celebration(id, before, session, parent).await;
                    saved.map(|_| ()).map_err(refusal)
                },
                cx,
            )
        });
        let planner = planner.downgrade();
        self.undoing = Some(cx.spawn(async move |this, cx| {
            let outcome = saved.await;
            let refused = outcome.is_err().then_some(change);
            let _ = planner.update(cx, |planner, cx| planner.shared_undone(refused, cx));
            let toast = match outcome {
                Ok(()) => Toast::confirmation(format!("Took back the change to {title}.")),
                Err(why) => Toast::failure(format!(
                    "The change to {title} wasn\u{2019}t taken back. {why}"
                )),
            };
            let _ = this.update(cx, |this, cx| this.say(toast, cx));
        }));
    }

    /// Waits until no form is saving and nothing is being written; `None` when
    /// that is so already.
    pub(crate) fn when_written(&self, cx: &mut Context<Self>) -> Option<Task<()>> {
        if !self.is_writing(cx) {
            return None;
        }
        let (tell, told) = async_channel::bounded(1);
        let mut follow = Vec::new();
        let weak = cx.weak_entity();
        let watch = Rc::new(move |cx: &mut App| {
            let writing = weak.read_with(cx, |this, cx| this.is_writing(cx));
            if !writing.unwrap_or(false) {
                let _ = tell.try_send(());
            }
        });
        let seen = watch.clone();
        follow.push(cx.observe(&self.store, move |_, _, cx| {
            let seen = seen.clone();
            cx.defer(move |cx| seen(cx));
        }));
        if let Some(form) = &self.form {
            follow.push(form.on_change(move |cx| watch(cx), cx));
        }
        Some(cx.spawn(async move |_, _| {
            let _follow = follow;
            let _ = told.recv().await;
        }))
    }

    fn is_writing(&self, cx: &App) -> bool {
        let saving = self.form.as_ref().is_some_and(|form| form.is_saving(cx));
        saving || self.store.read(cx).is_busy()
    }

    /// Has readiness measure `plans` after those the page asked for.
    fn measure_also(&self, plans: &[MassPlanId], cx: &mut Context<Self>) {
        let wanted = [self.asked.borrow().as_slice(), plans].concat();
        self.readiness
            .update(cx, |store, cx| store.request(&wanted, cx));
    }

    /// Says a Mass is added, offering to take it back.
    fn plan_added(
        &mut self,
        celebration: CelebrationId,
        plan: MassPlanId,
        made: MadeInStep,
        show: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if show {
            self.show(&[Key::Plan(plan)], celebration, window, cx);
            self.selected = [Key::Plan(plan)].into();
            self.open_made(plan, cx);
        }
        let name = self.plan_name(plan, cx);
        let said = format!("Added {name}.");
        let toast = self.undoable(said, made, celebration, name, cx);
        self.say(toast, cx);
    }

    /// Shows the plans a copy made, then says what was copied, what needs
    /// review and what stayed behind. Undo is offered once that is read.
    fn plans_copied(
        &mut self,
        celebration: CelebrationId,
        new: Vec<(MassPlanId, Summary)>,
        made: MadeInStep,
        show: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys: Vec<Key> = new.iter().map(|(plan, _)| Key::Plan(*plan)).collect();
        if show {
            self.show(&keys, celebration, window, cx);
            // One Mass opens at once; several stay on the list (Decision 84).
            if let [Key::Plan(plan)] = keys.as_slice() {
                self.open_made(*plan, cx);
            }
            self.selected = keys.into_iter().collect();
        }
        let records = self.store.read(cx).records();
        let title = records.plans.celebration(celebration);
        let title = title.map_or_else(
            |_| "the Celebration".to_owned(),
            |found| found.details().title.clone(),
        );
        let named: Vec<(String, Summary)> = new
            .into_iter()
            .map(|(plan, said)| (self.plan_name(plan, cx), said))
            .collect();
        let (said, name) = match named.as_slice() {
            [(name, _)] => (format!("Added {name}."), name.clone()),
            _ => (
                format!("Reused {} plans into {title}.", named.len()),
                format!("the plans reused into {title}"),
            ),
        };
        let blocks: Vec<(String, Summary)> = named
            .into_iter()
            .map(|(name, said)| (model::capitalized(&name), said))
            .collect();
        let toast = self.undoable(said, made, celebration, name, cx);
        if !show || self.presenting {
            self.say(toast, cx);
            return;
        }
        let overlays = self.overlays.clone();
        let blocks = Rc::new(blocks);
        let overlay = Overlay::dialog(format!("Copied into {title}"))
            .body(move |look, _, _| {
                let drawn = blocks.iter().map(|(name, said)| {
                    div()
                        .flex()
                        .flex_col()
                        .child(name.clone())
                        .child(summary::render(said, summary::AFTER, look))
                });
                div()
                    .debug_selector(|| "masses-copied".into())
                    .flex()
                    .flex_col()
                    .gap(px(look.preferences().scale.apply(tokens::spacing::GROUP)))
                    .children(drawn)
                    .into_any_element()
            })
            .primary("Done", |_, _| {})
            .on_close(move |_, cx| {
                let (overlays, toast) = (overlays.clone(), toast.clone());
                cx.defer(move |cx| overlays.notify(toast, cx));
            });
        self.overlays.open(overlay, window, cx);
    }

    /// What sentences call a plan that was just made.
    fn plan_name(&self, plan: MassPlanId, cx: &App) -> String {
        let listing = self.listing(cx);
        let name = listing.map(|listing| listing.name(Key::Plan(plan)));
        name.filter(|name| !name.is_empty())
            .unwrap_or_else(|| "the Mass".to_owned())
    }

    /// A toast saying `said`, whose Undo takes back what the step `made`.
    fn undoable(
        &self,
        said: String,
        made: MadeInStep,
        celebration: CelebrationId,
        name: String,
        cx: &mut Context<Self>,
    ) -> Toast {
        let weak = cx.weak_entity();
        Toast::confirmation(said).undo("Undo", move |_, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.undo_added(made.clone(), celebration, name.clone(), cx);
            });
        })
    }

    /// Posts `toast` once the shell has turned to the list a save asked for,
    /// which takes back the confirmations of the page it leaves.
    fn say(&self, toast: Toast, cx: &mut Context<Self>) {
        let overlays = self.overlays.clone();
        cx.defer(move |cx| overlays.notify(toast, cx));
    }

    fn undo_added(
        &mut self,
        made: MadeInStep,
        celebration: CelebrationId,
        name: String,
        cx: &mut Context<Self>,
    ) {
        // An edit not yet saved is written first, so that it counts as a change.
        if self.plan_unsaved(cx)
            && let Some(planner) = self.planner().cloned()
        {
            let flush = planner.update(cx, |planner, cx| planner.request_navigation(cx));
            cx.spawn(async move |this, cx| {
                let guard = flush.await;
                let _ = this.update(cx, |this, cx| match guard {
                    NavigationGuard::Proceed => this.undo_added(made, celebration, name, cx),
                    NavigationGuard::Blocked => {
                        let why = format!(
                            "Nothing was undone to {name}. What was made has been changed since."
                        );
                        this.say(Toast::failure(why), cx);
                    }
                });
            })
            .detach();
            return;
        }
        // Offered again, since pressing it spent the one there was.
        if self.store.read(cx).is_busy() {
            let said = "Ordo is still saving the last change. Undo once it has.".to_owned();
            let toast = self.undoable(said, made, celebration, name, cx);
            self.say(toast, cx);
            return;
        }
        self.selected.clear();
        let task = self.store.update(cx, |store, cx| {
            store.submit(
                move |source| async move { source.undo_adding(made).await.map_err(undo_refusal) },
                cx,
            )
        });
        let tab = self.tab;
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| {
                // The page of a Mass that was just taken back has nothing left.
                let records = this.store.read(cx).records();
                if this
                    .opened()
                    .is_some_and(|plan| records.stamp(PlanRecord::Plan(plan)).is_none())
                {
                    this.close_now(cx);
                }
                let toast = match outcome {
                    Ok(()) => Toast::confirmation(format!("Removed {name}.")),
                    Err(reason) => {
                        Toast::failure(format!("Nothing was undone to {name}. {reason}"))
                    }
                };
                this.say(toast, cx);
                this.focus_on(tab, vec![Key::Celebration(celebration)], cx);
            });
        })
        .detach();
    }
}
