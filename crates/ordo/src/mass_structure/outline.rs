//! What the outline remembers and what each gesture does. [`super::view`]
//! draws it.

use std::{
    cell::Cell,
    collections::{BTreeSet, HashMap},
    fmt,
    rc::Rc,
    time::Duration,
};

use domain::{
    identity::{EntityId, MassItemId, MassSectionId},
    mass_sections::{MassItem, MassSections, SectionError, SectionPlacement},
};
use gpui::{App, Context, FocusHandle, SharedString, Subscription, Task, Window};
use ui::{
    primitives::{
        field::{FieldEvent, FieldState},
        selection::{Choice, SelectionState},
    },
    scroll::Scroll,
};

use super::{Added, Change, Edit, Host, Lead, moves};
use super::{Destination, Step, view::Aim};

/// How long a drag rests over a closed section before it opens: long enough to
/// pass over one without opening it.
pub(super) const HOVER_OPEN: Duration = Duration::from_millis(600);

/// One row of the outline.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Key {
    /// The owner's [`Lead`] row.
    Lead,
    Section(MassSectionId),
    Item(MassItemId),
}

impl Key {
    /// The identity of a section or item; the lead row has none.
    pub(super) fn entity(self) -> Option<EntityId> {
        match self {
            Self::Lead => None,
            Self::Section(id) => Some(id.entity()),
            Self::Item(id) => Some(id.entity()),
        }
    }
}

/// Names the row's element ids.
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.entity() {
            Some(id) => fmt::Display::fmt(&id, f),
            None => f.write_str("lead"),
        }
    }
}

/// What a row's menu offers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RowAction {
    Rename,
    AddAbove,
    AddBelow,
    Up,
    Down,
    Remove,
}

/// A rename in place.
pub(super) struct Rename {
    pub key: Key,
    pub field: FieldState,
    /// The name it had, which Esc and a refused name bring back.
    original: SharedString,
    /// Whether anything was typed, so whether there is anything to end.
    typed: bool,
    /// Why what is typed now can't be the name.
    pub reason: Option<SharedString>,
    _events: Subscription,
}

/// The row of `shown` that takes the place of `gone`, which was in `before`.
/// For an item: the item above in its section, else the one below in it, else
/// the section's header, so adding again lands where it did. Otherwise the
/// nearest row, looking down first.
fn nearest(before: &[Key], gone: Key, shown: &[Key]) -> Option<Key> {
    let at = before.iter().position(|key| *key == gone).unwrap_or(0);
    let above = before.iter().take(at).rev();
    let below = before.iter().skip(at + 1);
    let left = |key: &&Key| shown.contains(key);
    if let Key::Item(_) = gone {
        let item = |key: &&Key| matches!(key, Key::Item(_));
        let header = above.clone().find(|key| !item(key));
        let section = above.clone().take_while(item);
        let section = section.chain(below.clone().take_while(item));
        if let Some(near) = section.chain(header).find(left) {
            return Some(*near);
        }
    }
    below.chain(above).find(left).copied()
}

fn fresh() -> EntityId {
    EntityId::from_random_bytes(*uuid::Uuid::new_v4().as_bytes())
}

/// Why a name is refused, in the outline's words.
fn refusal(error: SectionError, typed: &str) -> SharedString {
    match error {
        SectionError::BlankLabel => "A section needs a name".into(),
        SectionError::DuplicateLabel => {
            format!("Another section is already called {}", typed.trim()).into()
        }
        other => other.to_string().into(),
    }
}

/// Takes the keyboard to where a new item is filled in.
type Adopted = Rc<dyn Fn(MassItemId, &mut Window, &mut App)>;

/// Answers `true` when the owner took the keyboard elsewhere.
type Picked = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

pub(crate) struct Outline<I> {
    pub(super) host: Host<I>,
    /// The row **Add** goes below (Decision 321). There is always one.
    pub(super) selected: Option<Key>,
    /// The row that is the outline's one Tab stop.
    pub(super) current: Option<Key>,
    pub(super) closed: BTreeSet<MassSectionId>,
    pub(super) renaming: Option<Rename>,
    /// The **Add** menu under its button.
    pub(super) add: SelectionState,
    /// Whether the open menu's place has been scrolled into view.
    pub(super) place_revealed: Rc<Cell<bool>>,
    pub(super) focus: HashMap<Key, FocusHandle>,
    pub(super) menus: HashMap<Key, SelectionState>,
    /// The row that takes focus once a frame has drawn it.
    pending: Option<Key>,
    /// The row last scrolled into view.
    pub(super) revealed: Rc<Cell<Option<Key>>>,
    pub(super) scroll: Scroll,
    /// See [`Outline::set_lead`].
    pub(super) lead: Option<Lead>,
    /// See [`Outline::set_attention`].
    pub(super) attention: BTreeSet<MassItemId>,
    /// Every section and item last drawn, open sections or not.
    rows: Vec<Key>,
    /// The section each item was in when last drawn.
    homes: HashMap<MassItemId, MassSectionId>,
    /// Whether the next frame puts the keyboard back on the current row.
    refocus: bool,
    /// The row that stopped being current as the content changed, until a
    /// frame has seen whether it held the keyboard.
    left: Option<Key>,
    /// The closed section a drag is resting on.
    pub(super) hover: Option<(MassSectionId, Task<()>)>,
    /// What a drag is over.
    pub(super) aim: Option<Aim>,
    /// Nothing here changes the structure.
    pub(super) read_only: bool,
    /// Told that the operator picked an item; see [`Outline::on_pick`].
    picked: Option<Picked>,
    /// Takes a new item instead of renaming its row; see [`Outline::on_add`].
    adopted: Option<Adopted>,
}

impl<I: MassItem + Clone + 'static> Outline<I> {
    pub(crate) fn new(host: Host<I>, cx: &mut Context<Self>) -> Self {
        let mut outline = Self {
            host,
            selected: None,
            current: None,
            closed: BTreeSet::new(),
            renaming: None,
            add: SelectionState::new(Vec::<Choice>::new(), None, cx),
            place_revealed: Rc::default(),
            focus: HashMap::new(),
            menus: HashMap::new(),
            pending: None,
            revealed: Rc::default(),
            scroll: Scroll::new(),
            lead: None,
            attention: BTreeSet::new(),
            rows: Vec::new(),
            homes: HashMap::new(),
            refocus: false,
            left: None,
            hover: None,
            aim: None,
            read_only: false,
            picked: None,
            adopted: None,
        };
        outline.follow(cx);
        outline
    }

    /// Takes away everything that would change the structure, or gives it
    /// back. A rename in progress is dropped.
    pub(crate) fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.read_only, read_only) != read_only {
            self.renaming = None;
            cx.notify();
        }
    }

    /// Tells the owner when a click, **Enter** or **Space** picks an item.
    /// Moving through the rows and adding one do not.
    pub(crate) fn on_pick(
        mut self,
        picked: impl Fn(&mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.picked = Some(Rc::new(picked));
        self
    }

    /// Lets the owner take the keyboard for a new item, whose row is then not
    /// renamed.
    pub(crate) fn on_add(
        mut self,
        adopted: impl Fn(MassItemId, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.adopted = Some(Rc::new(adopted));
        self
    }

    /// Puts a row above the first section, or changes what it says.
    pub(crate) fn set_lead(&mut self, lead: Lead, cx: &mut Context<Self>) {
        // Told only of a change, as its observers answer by telling it again.
        if self.lead.as_ref() != Some(&lead) {
            self.lead = Some(lead);
            cx.notify();
        }
    }

    /// The items its owner says need attention, counted on their sections.
    pub(crate) fn set_attention(&mut self, items: BTreeSet<MassItemId>, cx: &mut Context<Self>) {
        if self.attention != items {
            self.attention = items;
            cx.notify();
        }
    }

    /// Whether the lead row is selected.
    pub(crate) fn lead_selected(&self) -> bool {
        self.selected == Some(Key::Lead)
    }

    /// The item its owner may show the details of.
    pub(crate) fn selected(&self) -> Option<MassItemId> {
        match self.selected {
            Some(Key::Item(id)) => Some(id),
            _ => None,
        }
    }

    /// Selects the row of `item` and takes the keyboard to it, as when coming
    /// back to it.
    pub(crate) fn select_item(&mut self, item: MassItemId, cx: &mut Context<Self>) {
        self.select(Key::Item(item), cx);
    }

    /// Selects the row of `item`, if it is there, and leaves the keyboard where
    /// it is.
    pub(crate) fn keep_selected(&mut self, item: MassItemId) {
        let key = Key::Item(item);
        if self.rows.contains(&key) {
            (self.selected, self.current) = (Some(key), Some(key));
        }
    }

    /// The same for the lead row, which is put there if it isn't yet.
    pub(crate) fn keep_lead(&mut self, lead: Lead, cx: &mut Context<Self>) {
        self.set_lead(lead, cx);
        (self.selected, self.current) = (Some(Key::Lead), Some(Key::Lead));
    }

    /// The section that is selected, when no item is.
    pub(crate) fn target(&self) -> Option<MassSectionId> {
        match self.selected {
            Some(Key::Section(id)) => Some(id),
            _ => None,
        }
    }

    /// Esc, for an owner that shows the outline on a surface Esc would close:
    /// closes an open menu or ends a rename first. `false` when there was
    /// neither.
    pub(crate) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let popups = self.menus.values().chain([&self.add]);
        let open = popups.into_iter().find(|popup| popup.is_open(cx)).cloned();
        if let Some(popup) = open {
            popup.close(window, cx);
        } else if self.renaming.is_some() {
            self.cancel_rename(cx);
        } else {
            return false;
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn is_closed(&self, section: MassSectionId) -> bool {
        self.closed.contains(&section)
    }

    #[cfg(test)]
    pub(crate) fn rename_refusal(&self) -> Option<SharedString> {
        self.renaming.as_ref()?.reason.clone()
    }

    /// Whether the row of this section or item holds the keyboard.
    #[cfg(test)]
    pub(crate) fn is_focused(&self, id: EntityId, window: &Window) -> bool {
        let mut rows = self.focus.iter();
        rows.any(|(key, handle)| key.entity() == Some(id) && handle.is_focused(window))
    }

    pub(super) fn sections(&self, cx: &App) -> MassSections<I> {
        (self.host.sections)(cx)
    }

    pub(super) fn row_focus(&mut self, key: Key, cx: &mut App) -> FocusHandle {
        let handle = self.focus.entry(key).or_insert_with(|| cx.focus_handle());
        let stop = self.current == Some(key);
        *handle = handle.clone().tab_stop(stop);
        handle.clone()
    }

    /// The rows on screen, top to bottom.
    pub(super) fn visible(&self, sections: &MassSections<I>) -> Vec<Key> {
        let lead = self.lead.is_some().then_some(Key::Lead);
        let mut rows: Vec<Key> = lead.into_iter().collect();
        for section in sections.sections() {
            rows.push(Key::Section(section.id()));
            if !self.closed.contains(&section.id()) {
                rows.extend(section.items().iter().map(|item| Key::Item(item.id())));
            }
        }
        rows
    }

    /// Brings the selection and the current row into line with the content:
    /// opens a section something came back into, and forgets what is gone. An
    /// owner calls it when the content changes while the outline isn't drawn.
    pub(crate) fn follow(&mut self, cx: &App) {
        let sections = self.sections(cx);
        let seen = !self.rows.is_empty();
        let mut rows = Vec::new();
        let mut homes = HashMap::new();
        for section in sections.sections() {
            rows.push(Key::Section(section.id()));
            for item in section.items() {
                // Only what arrived since the last look: closing stays closed.
                if seen && self.homes.get(&item.id()) != Some(&section.id()) {
                    self.closed.remove(&section.id());
                }
                homes.insert(item.id(), section.id());
                rows.push(Key::Item(item.id()));
            }
        }
        self.homes = homes;
        let before = std::mem::replace(&mut self.rows, rows);
        let lead = self.lead.is_some();
        let has = |key: &Key| (lead && *key == Key::Lead) || self.rows.contains(key);
        if self.renaming.as_ref().is_some_and(|r| !has(&r.key)) {
            self.renaming = None;
        }
        let shown = self.visible(&sections);
        // A structure opens on its first section, below any lead row.
        let first = shown.iter().find(|key| **key != Key::Lead).copied();
        // What came back, as by Undo of a removal, is what is selected.
        let back = self.rows.iter().find(|key| seen && !before.contains(key));
        if let Some(back) = back.copied() {
            // The keyboard comes along when it was on the selected row.
            if self.current == self.selected
                && let Some(current) = self.current.replace(back)
            {
                self.left = Some(current);
            }
            self.selected = Some(back);
        } else if self.selected.is_none_or(|key| !has(&key)) {
            let near = self
                .selected
                .and_then(|gone| nearest(&before, gone, &shown));
            self.selected = near.or(first);
        }
        if let Some(current) = self.current.filter(|key| !has(key)) {
            self.left = Some(current);
            self.current = nearest(&before, current, &shown);
        }
        if self.current.is_none_or(|key| !shown.contains(&key)) {
            self.current = first;
        }
    }

    /// [`Self::follow`] for a frame, which also moves the keyboard with the
    /// current row.
    pub(super) fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow(cx);
        if let Some(left) = self.left.take() {
            let held = self.focus.get(&left);
            if held.is_some_and(|handle| handle.contains_focused(window, cx)) {
                self.pending = self.current;
            }
        }
        if std::mem::take(&mut self.refocus) {
            self.pending = self.current;
        }
        self.focus
            .retain(|key, _| *key == Key::Lead || self.rows.contains(key));
        self.menus.retain(|key, _| self.rows.contains(key));
        if let Some(key) = self.pending.take() {
            self.revealed.set(None);
            let handle = self.row_focus(key, cx);
            // The row is drawn by this very render, so focus moves after it.
            window.defer(cx, move |window, cx| handle.focus(window, cx));
        }
    }

    /// Makes `key` the current row, opens what hides it and focuses it.
    pub(super) fn focus_row(&mut self, key: Key, cx: &mut Context<Self>) {
        self.current = Some(key);
        self.pending = Some(key);
        if let Key::Item(id) = key {
            let sections = self.sections(cx);
            let at = moves::place_of(&sections, id);
            if let Some(section) = at.and_then(|(at, _)| sections.sections().get(at)) {
                self.closed.remove(&section.id());
            }
        }
        cx.notify();
    }

    /// Selects the row of an item or a section header and focuses it.
    pub(super) fn select(&mut self, key: Key, cx: &mut Context<Self>) {
        self.selected = Some(key);
        self.focus_row(key, cx);
    }

    /// [`Self::select`] by the operator's own choice of a row. `true` when the
    /// owner took the keyboard, which then does not go to the row.
    pub(super) fn pick(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.select(key, cx);
        // The lead row has a pane of its own to go to, as an item has.
        let picked = self.picked.clone();
        let picked = picked.filter(|_| !matches!(key, Key::Section(_)));
        let taken = picked.is_some_and(|picked| picked(window, cx));
        if taken {
            self.pending = None;
        }
        taken
    }

    pub(super) fn set_open(&mut self, id: MassSectionId, open: bool, cx: &mut Context<Self>) {
        if open {
            self.closed.remove(&id);
        } else {
            self.closed.insert(id);
            if let Some(Key::Item(item)) = self.selected
                && self.homes.get(&item) == Some(&id)
            {
                self.selected = Some(Key::Section(id));
            }
            // Focus must not stay on a row that is now hidden.
            let sections = self.sections(cx);
            let hidden = self
                .current
                .is_some_and(|key| !self.visible(&sections).contains(&key));
            if hidden {
                self.focus_row(Key::Section(id), cx);
            }
        }
        cx.notify();
    }

    /// Puts the keyboard on the first row.
    pub(crate) fn focus_first(&mut self, cx: &mut Context<Self>) {
        let first = self.sections(cx).sections().first().map(|s| s.id());
        if let Some(first) = first {
            self.focus_row(Key::Section(first), cx);
        }
    }

    /// Puts the keyboard back on the current row, as after an Undo taken from
    /// outside the outline.
    pub(crate) fn focus_current(&mut self, cx: &mut Context<Self>) {
        self.refocus = true;
        cx.notify();
    }

    /// Drops a wish for the keyboard that no frame has met yet, for an owner
    /// that gave the keyboard to something else.
    pub(crate) fn forget_focus(&mut self) {
        self.refocus = false;
        self.pending = None;
    }

    pub(crate) fn expand_all(&mut self, cx: &mut Context<Self>) {
        self.closed.clear();
        cx.notify();
    }

    /// Closes every section. Focus stays where it is, on the button.
    pub(crate) fn collapse_all(&mut self, cx: &mut Context<Self>) {
        let sections = self.sections(cx);
        if let Some(Key::Item(id)) = self.current {
            let at = moves::place_of(&sections, id);
            let home = at.and_then(|(at, _)| sections.sections().get(at));
            self.current = home.map(|section| Key::Section(section.id()));
        }
        let all = sections.sections().iter();
        self.closed.extend(all.map(|section| section.id()));
        if let Some(Key::Item(item)) = self.selected {
            self.selected = self.homes.get(&item).map(|home| Key::Section(*home));
        }
        cx.notify();
    }

    /// Moves focus along the visible rows.
    pub(super) fn walk(&mut self, from: Key, key: &str, cx: &mut Context<Self>) -> bool {
        let rows = self.visible(&self.sections(cx));
        let Some(at) = rows.iter().position(|row| *row == from) else {
            return false;
        };
        let to = match key {
            "up" => at.saturating_sub(1),
            "down" => (at + 1).min(rows.len() - 1),
            "home" => 0,
            "end" => rows.len() - 1,
            _ => return false,
        };
        if let Some(row) = rows.get(to) {
            self.focus_row(*row, cx);
        }
        true
    }

    /// Makes one discrete change and reports whether the owner took it.
    fn structure(
        &mut self,
        edit: Edit<I>,
        done: impl Into<SharedString>,
        added: Option<Added>,
        cx: &mut Context<Self>,
    ) -> bool {
        let change = Change::Structure {
            edit,
            done: done.into(),
            added,
        };
        let taken = (self.host.apply)(change, cx);
        cx.notify();
        taken
    }

    fn title_of(&self, sections: &MassSections<I>, id: MassItemId) -> SharedString {
        let item = sections.item(id);
        item.map_or_else(SharedString::default, |item| {
            (self.host.describe)(item).title
        })
    }

    fn label_of(sections: &MassSections<I>, id: MassSectionId) -> SharedString {
        let section = sections.section(id);
        section.map_or_else(SharedString::default, |s| s.label().to_owned().into())
    }

    /// Alt+Up and Alt+Down, and **Move up** and **Move down**.
    pub(super) fn step(&mut self, key: Key, step: Step, cx: &mut Context<Self>) {
        let sections = self.sections(cx);
        match key {
            Key::Lead => {}
            Key::Item(id) => {
                if let Some(to) = moves::step_item(&sections, id, step) {
                    self.move_item(id, to, cx);
                }
            }
            Key::Section(id) => {
                if let Some(index) = moves::step_section(&sections, id, step) {
                    self.move_section(id, index, cx);
                }
            }
        }
    }

    fn move_item(&mut self, id: MassItemId, to: Destination, cx: &mut Context<Self>) {
        let sections = self.sections(cx);
        let from = moves::place_of(&sections, id).and_then(|(at, _)| sections.sections().get(at));
        let done = if from.is_some_and(|from| from.id() == to.section) {
            format!("{} moved", self.title_of(&sections, id))
        } else {
            format!("Moved to {}", Self::label_of(&sections, to.section))
        };
        let edit = Edit::MoveItem {
            id,
            section: to.section,
            index: to.index,
        };
        if self.structure(edit, done, None, cx) {
            self.closed.remove(&to.section);
            self.focus_row(Key::Item(id), cx);
        }
    }

    fn move_section(&mut self, id: MassSectionId, index: usize, cx: &mut Context<Self>) {
        let edit = Edit::MoveSection { id, index };
        if self.structure(edit, "Section moved", None, cx) {
            self.focus_row(Key::Section(id), cx);
        }
    }

    /// Delete on an item, or **Remove** in either menu.
    pub(super) fn remove(&mut self, key: Key, cx: &mut Context<Self>) {
        let sections = self.sections(cx);
        let taken = match key {
            Key::Lead => false,
            Key::Item(id) => {
                let done = format!("{} removed", self.title_of(&sections, id));
                self.structure(Edit::RemoveItem(id), done, None, cx)
            }
            Key::Section(id) => {
                self.structure(Edit::RemoveSection(id), "Section removed", None, cx)
            }
        };
        // A menu leaves the keyboard on its own button, which goes with the
        // row: it moves to the row's neighbor, where Ctrl+Z works at once.
        if taken {
            // The nearest row left takes the selection with the keyboard.
            self.selected = Some(key);
            self.current = Some(key);
            self.focus_current(cx);
        }
    }

    /// Adds a section under a name no other section has, and renames it.
    pub(super) fn add_section(
        &mut self,
        placement: SectionPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sections = self.sections(cx);
        let id = MassSectionId::from_entity(fresh());
        // One more name than there are sections is always enough.
        let label = (1..=sections.sections().len() + 1)
            .map(|n| match n {
                1 => "New section".to_owned(),
                n => format!("New section {n}"),
            })
            .find(|label| {
                let edit = Edit::AddSection {
                    placement,
                    id,
                    label: label.clone(),
                };
                edit.apply(&mut sections.clone()).is_ok()
            });
        let Some(label) = label else { return };
        let edit = Edit::AddSection {
            placement,
            id,
            label,
        };
        if self.structure(edit, "Section added", Some(Added::Section(id)), cx) {
            self.selected = Some(Key::Section(id));
            self.current = Some(Key::Section(id));
            self.start_rename(Key::Section(id), window, cx);
        }
    }

    /// Where **Add** would put something now.
    pub(super) fn destination(&self, sections: &MassSections<I>) -> Option<Destination> {
        // The lead row stands before every section, so what is added below it
        // starts the first one.
        if self.lead_selected() {
            let first = sections.sections().first()?.id();
            return Some(Destination {
                section: first,
                index: 0,
            });
        }
        moves::destination(sections, self.selected(), self.target())
    }

    /// Adds what the Add menu offers at `at`, selects it and renames it.
    pub(super) fn add_item(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let sections = self.sections(cx);
        let Some(to) = self.destination(&sections) else {
            return;
        };
        let Some(addition) = self.host.additions.get(at) else {
            return;
        };
        let Ok(make) = addition.make.clone() else {
            return;
        };
        let id = MassItemId::from_entity(fresh());
        let Some(item) = make(id) else { return };
        let done = format!(
            "{} added to {}",
            addition.label,
            Self::label_of(&sections, to.section)
        );
        let edit = Edit::AddItem {
            section: to.section,
            index: to.index,
            item,
        };
        if self.structure(edit, done, Some(Added::Item(id)), cx) {
            self.selected = Some(Key::Item(id));
            self.closed.remove(&to.section);
            self.current = Some(Key::Item(id));
            match self.adopted.clone() {
                Some(adopted) => {
                    // The row must not take the keyboard back.
                    self.pending = None;
                    window.defer(cx, move |window, cx| adopted(id, window, cx));
                    cx.notify();
                }
                None => self.start_rename(Key::Item(id), window, cx),
            }
        }
    }

    /// Whether a click is the second of a double click on an **Add** choice,
    /// which lands on whatever row was under the menu: it neither selects nor
    /// renames that row.
    pub(super) fn stray(&self, key: Key, clicks: usize) -> bool {
        clicks > 1 && self.selected != Some(key)
    }

    pub(super) fn act(
        &mut self,
        key: Key,
        action: RowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (action, key) {
            (RowAction::Rename, _) => self.start_rename(key, window, cx),
            (RowAction::AddAbove, Key::Section(id)) => {
                self.add_section(SectionPlacement::Above(id), window, cx);
            }
            (RowAction::AddBelow, Key::Section(id)) => {
                self.add_section(SectionPlacement::Below(id), window, cx);
            }
            (RowAction::AddAbove | RowAction::AddBelow, Key::Item(_) | Key::Lead) => {}
            (RowAction::Up, _) => self.step(key, Step::Up, cx),
            (RowAction::Down, _) => self.step(key, Step::Down, cx),
            (RowAction::Remove, _) => self.remove(key, cx),
        }
    }

    pub(super) fn start_rename(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let sections = self.sections(cx);
        let original = match key {
            Key::Lead => return,
            Key::Item(id) => self.title_of(&sections, id),
            Key::Section(id) => Self::label_of(&sections, id),
        };
        let field = FieldState::new(window, cx);
        field.set_value(original.clone(), window, cx);
        let weak = cx.weak_entity();
        let events = field.subscribe(cx, move |event, cx| {
            let _ = weak.update(cx, |outline, cx| match event {
                FieldEvent::Changed => outline.typed(cx),
                FieldEvent::FocusLeft => outline.end_rename(key, cx),
            });
        });
        self.current = Some(key);
        // A row about to take focus, as after the first click of a double
        // click, would blur the field.
        self.pending = None;
        self.renaming = Some(Rename {
            key,
            field: field.clone(),
            original,
            typed: false,
            reason: None,
            _events: events,
        });
        // Drawn by the next frame, and only then can it take the keyboard.
        window.defer(cx, move |window, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
        cx.notify();
    }

    /// The change that renames `key`, or why it can't be called that.
    fn renamed(
        &self,
        sections: &MassSections<I>,
        key: Key,
        name: &str,
    ) -> Result<Edit<I>, SharedString> {
        match key {
            Key::Lead => Err(SharedString::default()),
            Key::Section(id) => {
                let edit = Edit::RenameSection {
                    id,
                    label: name.to_owned(),
                };
                let tried = edit.clone().apply(&mut sections.clone());
                tried.map_err(|error| refusal(error, name)).map(|()| edit)
            }
            Key::Item(id) => {
                let item = sections.item(id).ok_or_else(SharedString::default)?;
                (self.host.retitle)(item, name).map(Edit::ReplaceItem)
            }
        }
    }

    /// Every keystroke is saved as typing. A name that is refused leaves the
    /// old one in place, so nothing half typed is ever kept.
    fn typed(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = &self.renaming else { return };
        let (key, original) = (rename.key, rename.original.clone());
        let name = rename.field.value(cx);
        let sections = self.sections(cx);
        let (edit, reason) = match self.renamed(&sections, key, &name) {
            Ok(edit) => (Some(edit), None),
            Err(reason) => (self.renamed(&sections, key, &original).ok(), Some(reason)),
        };
        if let Some(edit) = edit {
            (self.host.apply)(Change::Typing(edit), cx);
        }
        if let Some(rename) = &mut self.renaming {
            rename.reason = reason;
            rename.typed = true;
        }
        cx.notify();
    }

    fn end_rename(&mut self, key: Key, cx: &mut Context<Self>) {
        if let Some(rename) = self.renaming.take_if(|r| r.key == key) {
            self.settle(&rename, cx);
            cx.notify();
        }
    }

    /// Each rename is its own typing session, so its own Undo step.
    fn settle(&mut self, rename: &Rename, cx: &mut Context<Self>) {
        if rename.typed {
            (self.host.apply)(Change::Settled, cx);
        }
    }

    /// Enter. A refused name keeps the field open with its reason.
    pub(super) fn commit_rename(&mut self, cx: &mut Context<Self>) {
        if let Some(rename) = self.renaming.take_if(|r| r.reason.is_none()) {
            self.settle(&rename, cx);
            self.focus_row(rename.key, cx);
        }
    }

    /// Esc: the old name again.
    pub(super) fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = self.renaming.take() else {
            return;
        };
        let sections = self.sections(cx);
        if rename.typed
            && let Ok(edit) = self.renamed(&sections, rename.key, &rename.original)
        {
            (self.host.apply)(Change::Typing(edit), cx);
            self.settle(&rename, cx);
        }
        self.focus_row(rename.key, cx);
    }

    /// A row was dropped on `onto`; `after` when on its lower half.
    pub(super) fn dropped(&mut self, dragged: Key, onto: Key, after: bool, cx: &mut Context<Self>) {
        self.hover = None;
        self.aim = None;
        let sections = self.sections(cx);
        match (dragged, onto) {
            (Key::Item(dragged), Key::Item(onto)) => {
                if let Some(to) = moves::drop_on_item(&sections, dragged, onto, after) {
                    self.move_item(dragged, to, cx);
                }
            }
            (Key::Item(dragged), Key::Section(onto)) => {
                if let Some(to) = moves::drop_on_section(&sections, dragged, onto) {
                    self.move_item(dragged, to, cx);
                }
            }
            (Key::Section(dragged), Key::Section(onto)) => {
                if let Some(index) = moves::drop_section(&sections, dragged, onto, after) {
                    self.move_section(dragged, index, cx);
                }
            }
            // Nothing is dropped on the lead row, and it is not dragged.
            (Key::Lead, _) | (_, Key::Lead) => {}
            (Key::Section(dragged), Key::Item(onto)) => {
                let at = moves::place_of(&sections, onto);
                let onto = at.and_then(|(at, _)| sections.sections().get(at));
                if let Some(onto) = onto
                    && let Some(index) = moves::drop_section(&sections, dragged, onto.id(), after)
                {
                    self.move_section(dragged, index, cx);
                }
            }
        }
        // What was moved is what is chosen and holds the keyboard.
        self.select(dragged, cx);
    }

    /// A dragged item is over a closed section's header, or has left it.
    pub(super) fn resting_on(&mut self, id: MassSectionId, over: bool, cx: &mut Context<Self>) {
        let waiting = self.hover.as_ref().is_some_and(|(at, _)| *at == id);
        if !over {
            if waiting {
                self.hover = None;
            }
        } else if !waiting && self.closed.contains(&id) {
            let task = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(HOVER_OPEN).await;
                let _ = this.update(cx, |this, cx| {
                    // Only while the drag that started this is still going.
                    if cx.has_active_drag() {
                        this.set_open(id, true, cx);
                    }
                });
            });
            self.hover = Some((id, task));
        }
    }
}
