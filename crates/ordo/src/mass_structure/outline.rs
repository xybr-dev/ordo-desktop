//! What the outline remembers and what each gesture does. [`super::view`]
//! draws it.

use std::{
    cell::Cell,
    collections::{BTreeSet, HashMap},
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

use super::{Added, Change, Edit, Host, moves};
use super::{Destination, Step, view::Aim};

/// How long a drag rests over a closed section before it opens: long enough to
/// pass over one without opening it.
pub(super) const HOVER_OPEN: Duration = Duration::from_millis(600);

/// One row of the outline.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Key {
    Section(MassSectionId),
    Item(MassItemId),
}

impl Key {
    pub(super) fn entity(self) -> EntityId {
        match self {
            Self::Section(id) => id.entity(),
            Self::Item(id) => id.entity(),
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

pub(crate) struct Outline<I> {
    pub(super) host: Host<I>,
    pub(super) selected: Option<MassItemId>,
    /// The section **Add** appends to while no item is selected.
    pub(super) target: Option<MassSectionId>,
    /// The row that is the outline's one Tab stop.
    pub(super) current: Option<Key>,
    pub(super) closed: BTreeSet<MassSectionId>,
    pub(super) renaming: Option<Rename>,
    pub(super) adding: bool,
    pub(super) add_focus: FocusHandle,
    pub(super) add_into: SelectionState,
    pub(super) focus: HashMap<Key, FocusHandle>,
    pub(super) menus: HashMap<Key, SelectionState>,
    /// The row that takes focus once a frame has drawn it.
    pending: Option<Key>,
    /// The row last scrolled into view.
    pub(super) revealed: Rc<Cell<Option<Key>>>,
    pub(super) scroll: Scroll,
    /// Every row last drawn, open sections or not.
    rows: Vec<Key>,
    /// The section each item was in when last drawn.
    homes: HashMap<MassItemId, MassSectionId>,
    /// Whether the next frame puts the keyboard back on the current row.
    refocus: bool,
    /// The addition last scrolled into view.
    pub(super) offer_revealed: Rc<Cell<Option<usize>>>,
    /// The closed section a drag is resting on.
    pub(super) hover: Option<(MassSectionId, Task<()>)>,
    /// What a drag is over.
    pub(super) aim: Option<Aim>,
}

impl<I: MassItem + Clone + 'static> Outline<I> {
    pub(crate) fn new(host: Host<I>, cx: &mut Context<Self>) -> Self {
        Self {
            host,
            selected: None,
            target: None,
            current: None,
            closed: BTreeSet::new(),
            renaming: None,
            adding: false,
            add_focus: cx.focus_handle().tab_stop(true),
            add_into: SelectionState::new(Vec::<Choice>::new(), None, cx),
            focus: HashMap::new(),
            menus: HashMap::new(),
            pending: None,
            revealed: Rc::default(),
            scroll: Scroll::new(),
            rows: Vec::new(),
            homes: HashMap::new(),
            refocus: false,
            offer_revealed: Rc::default(),
            hover: None,
            aim: None,
        }
    }

    /// The item its owner may show the details of.
    pub(crate) fn selected(&self) -> Option<MassItemId> {
        self.selected
    }

    /// The section chosen while no item is.
    pub(crate) fn target(&self) -> Option<MassSectionId> {
        self.target
    }

    /// Esc, for an owner that shows the outline on a surface Esc would close:
    /// closes an open popup, ends a rename or closes the Add panel first.
    /// `false` when there was none.
    pub(crate) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let popups = self.menus.values().chain([&self.add_into]);
        let open = popups.into_iter().find(|popup| popup.is_open(cx)).cloned();
        if let Some(popup) = open {
            popup.close(window, cx);
        } else if self.renaming.is_some() {
            self.cancel_rename(cx);
        } else if self.adding {
            self.set_adding(false, window, cx);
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

    #[cfg(test)]
    pub(crate) fn add_choice(&self, cx: &App) -> Option<usize> {
        self.add_into.selected(cx)
    }

    /// Whether the row of this section or item holds the keyboard.
    #[cfg(test)]
    pub(crate) fn is_focused(&self, id: EntityId, window: &Window) -> bool {
        let mut rows = self.focus.iter();
        rows.any(|(key, handle)| key.entity() == id && handle.is_focused(window))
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
        let mut rows = Vec::new();
        for section in sections.sections() {
            rows.push(Key::Section(section.id()));
            if !self.closed.contains(&section.id()) {
                rows.extend(section.items().iter().map(|item| Key::Item(item.id())));
            }
        }
        rows
    }

    /// Brings what the outline remembers into line with the content: opens a
    /// section something came back into, and forgets what is gone.
    pub(super) fn sync(
        &mut self,
        sections: &MassSections<I>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut rows = Vec::new();
        let mut homes = HashMap::new();
        for section in sections.sections() {
            rows.push(Key::Section(section.id()));
            for item in section.items() {
                // Only what arrived since the last frame: closing stays closed.
                if !self.rows.is_empty() && self.homes.get(&item.id()) != Some(&section.id()) {
                    self.closed.remove(&section.id());
                }
                homes.insert(item.id(), section.id());
                rows.push(Key::Item(item.id()));
            }
        }
        self.homes = homes;
        let gone = |key: &Key| !rows.contains(key);
        if self.selected.is_some_and(|id| gone(&Key::Item(id))) {
            self.selected = None;
        }
        if self.target.is_some_and(|id| gone(&Key::Section(id))) {
            self.target = None;
        }
        if self.renaming.as_ref().is_some_and(|r| gone(&r.key)) {
            self.renaming = None;
        }
        if let Some(current) = self.current.filter(gone) {
            // The nearest row that still shows, looking down first.
            let at = self
                .rows
                .iter()
                .position(|key| *key == current)
                .unwrap_or(0);
            let near = self.rows.iter().skip(at + 1);
            let near = near.chain(self.rows.iter().take(at).rev());
            let shown = self.visible(sections);
            let next = near.copied().find(|key| shown.contains(key));
            let held = self.focus.get(&current);
            if held.is_some_and(|handle| handle.contains_focused(window, cx)) {
                self.pending = next;
            }
            self.current = next;
        }
        if self
            .current
            .is_none_or(|key| !self.visible(sections).contains(&key))
        {
            self.current = self.visible(sections).first().copied();
        }
        if std::mem::take(&mut self.refocus) {
            self.pending = self.current;
        }
        self.focus.retain(|key, _| rows.contains(key));
        self.menus.retain(|key, _| rows.contains(key));
        self.rows = rows;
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

    pub(super) fn select_item(&mut self, id: MassItemId, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.target = None;
        self.focus_row(Key::Item(id), cx);
    }

    /// A header makes its section the insertion target (Decision 177).
    pub(super) fn target_section(&mut self, id: MassSectionId, cx: &mut Context<Self>) {
        self.target = Some(id);
        self.selected = None;
        self.focus_row(Key::Section(id), cx);
    }

    pub(super) fn set_open(&mut self, id: MassSectionId, open: bool, cx: &mut Context<Self>) {
        if open {
            self.closed.remove(&id);
        } else {
            self.closed.insert(id);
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
            self.target = Some(id);
            self.selected = None;
            self.current = Some(Key::Section(id));
            self.start_rename(Key::Section(id), window, cx);
        }
    }

    /// Where the Add panel would put something now.
    pub(super) fn destination(&self, sections: &MassSections<I>) -> Option<Destination> {
        moves::destination(sections, self.selected, self.target)
    }

    /// Adds what the Add panel offers at `at` and renames it.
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
            self.adding = false;
            self.selected = Some(id);
            self.target = None;
            self.closed.remove(&to.section);
            self.current = Some(Key::Item(id));
            self.start_rename(Key::Item(id), window, cx);
        }
    }

    pub(super) fn set_adding(&mut self, adding: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = adding;
        if adding {
            // The panel heads the scroll area.
            self.scroll.handle().set_offset(Default::default());
            self.offer_revealed.set(None);
        } else {
            self.add_focus.clone().focus(window, cx);
        }
        cx.notify();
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
            (RowAction::AddAbove | RowAction::AddBelow, Key::Item(_)) => {}
            (RowAction::Up, _) => self.step(key, Step::Up, cx),
            (RowAction::Down, _) => self.step(key, Step::Down, cx),
            (RowAction::Remove, _) => self.remove(key, cx),
        }
    }

    pub(super) fn start_rename(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let sections = self.sections(cx);
        let original = match key {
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
        match dragged {
            Key::Item(id) => self.select_item(id, cx),
            Key::Section(id) => self.target_section(id, cx),
        }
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
