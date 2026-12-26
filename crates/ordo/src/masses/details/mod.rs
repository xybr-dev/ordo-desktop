//! **Mass details**: a floating slideover over the planner, with what the
//! Celebration shares among its Masses and what is this Mass's own (Decisions
//! 82 and 89).
//!
//! [`MassDetails`] holds the controls. What is this Mass's own goes into the
//! planner's working copy as it changes, so autosave, Undo and leaving work as
//! they do for the outline. The planner holds it while its slideover is up.

mod shared_undo;
mod view;

use std::{cell::Cell, collections::HashMap, rc::Rc};

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{CelebrationId, ChoirId, MassPlanId, RevisionId},
    mass_planning::{ItemContent, MassPlanError, MassPlans, PlanDetails, Schedule},
    song_library::languages,
};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, SharedString, Subscription,
    WeakEntity, Window,
};
use storage::MassPlanContent;
use ui::{
    overlay::{Overlay, OverlayHost, Toast},
    primitives::selection::{Choice, SelectionState},
};

use super::{
    editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
    index::{both_clocks, store::MassesStore},
    leaving::Then,
    planner::Planner,
};
use crate::{
    edit_session::SaveState,
    library::binding::{Input, InputSlot, TextHost, Texts},
    songs::LibraryStore,
};

pub(super) use shared_undo::{SharedChange, SharedUndo, UndoShared, back_steps};

pub(super) const TITLE: &str = "Mass details";
/// Under the title, which stays in view while the fields scroll.
const AUTOSAVED: &str = "Saved as you change them";
const NOT_SAVED: &str = "Couldn\u{2019}t save the latest changes. What you typed is kept.";
/// The title of the question asked before the slideover closes over something
/// that is not saved.
pub(super) const LEAVE_TITLE: &str = "Close Mass details?";
const NOT_ASSIGNED: &str = "Not assigned";
const SAVE_FAILED: &str = "The latest changes to this Mass aren\u{2019}t saved. They stay on its \
    page, where you can try again.";

const UNDO_LANGUAGE: &str = "Ctrl+Z takes the change of language back.";

/// Asks the page for the editor of the Celebration of this Mass.
pub(super) struct EditCelebration(pub CelebrationId);

impl EventEmitter<EditCelebration> for Planner {}

/// A text typed into an input of its own.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum TextSlot {
    Time,
    Notes,
}

impl InputSlot for TextSlot {
    fn is_line(self) -> bool {
        self == Self::Time
    }
}

/// A name with suggestions, which may also be any other text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum NameSlot {
    Presider,
    Location,
}

impl NameSlot {
    const ALL: [Self; 2] = [Self::Presider, Self::Location];

    fn key(self) -> &'static str {
        match self {
            Self::Presider => "mass-details-presider",
            Self::Location => "mass-details-location",
        }
    }

    fn of(self, details: &PlanDetails) -> &Option<String> {
        match self {
            Self::Presider => &details.presider,
            Self::Location => &details.location,
        }
    }

    fn of_mut(self, details: &mut PlanDetails) -> &mut Option<String> {
        match self {
            Self::Presider => &mut details.presider,
            Self::Location => &mut details.location,
        }
    }
}

struct NameField {
    state: SelectionState,
    /// The stored name the field last showed or wrote.
    shown: String,
    /// The text last taken from the field, which tells of no change itself.
    seen: SharedString,
}

/// What changing the language marks for review.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Marks {
    readings: usize,
    psalms: usize,
    /// Readings and Psalms that are marked already.
    already: usize,
}

impl Marks {
    /// The items that get a mark, or none.
    fn named(self) -> Option<String> {
        let counted = |count: usize, one: &str| match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            _ => Some(format!("{count} {one}s")),
        };
        let readings = counted(self.readings, "Reading");
        let psalms = counted(self.psalms, "Psalm");
        match (readings, psalms) {
            (Some(readings), Some(psalms)) => Some(format!("{readings} and {psalms}")),
            (readings, psalms) => readings.or(psalms),
        }
    }

    /// What is said before the language is changed.
    fn before(self) -> String {
        let marked = match self.named() {
            Some(named) => format!("{named} will be marked for review."),
            None => "No Reading or Psalm will be marked for review.".to_owned(),
        };
        let already = match self.already {
            0 => "",
            1 => " 1 is marked already and stays so.",
            _ => " Those marked already stay so.",
        };
        format!("{marked}{already} Nothing is translated: all words and Songs stay as they are.")
    }
}

/// The last change of language made here.
struct Marked {
    language: &'static str,
    said: String,
    /// How many changes the page had counted once it was made.
    changes: u64,
}

pub(super) struct MassDetails {
    planner: WeakEntity<Planner>,
    store: Entity<MassesStore>,
    library: Entity<LibraryStore>,
    overlays: OverlayHost,
    surface: usize,
    closed: bool,
    /// Whether the line under the title says that the last save failed.
    says_failed: bool,
    texts: Texts<TextSlot, ()>,
    /// The time as this typing session found it.
    time_before: Option<CivilTime>,
    day: SelectionState,
    language: SelectionState,
    /// The Choirs offered after **Not assigned**, in their order.
    choirs: Vec<ChoirId>,
    choir: SelectionState,
    names: [NameField; 2],
    /// How many Masses in use the Celebration has.
    masses: usize,
    marked: Option<Marked>,
    /// Holds the keyboard until a control does, so Ctrl+Z works at once.
    focus: FocusHandle,
    /// The controls that are scrolled into view once the keyboard is in them.
    parts: HashMap<&'static str, FocusHandle>,
    revealed: Rc<Cell<Option<&'static str>>>,
    _follow: Vec<Subscription>,
}

impl MassDetails {
    /// Opens the slideover of `planner`, unless something stands over the page.
    /// `opener` is what was pressed.
    pub(super) fn open(
        planner: &Entity<Planner>,
        opener: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let held = planner.read(cx);
        let overlays = held.overlays().clone();
        if overlays.depth(cx) > 0 {
            return;
        }
        // Where the keyboard goes back to when it closes.
        opener.focus(window, cx);
        let details = cx.new(|cx| Self::new(planner, window, cx));
        planner.update(cx, |planner, cx| {
            planner.details_slideover = Some(details.clone());
            cx.notify();
        });
        let surface = overlays.open(Self::slideover(&details), window, cx);
        details.update(cx, |details, cx| {
            details.surface = surface;
            details.focus.focus(window, cx);
            // The planner may have been unable to save before this opened.
            details.say_saving(cx);
        });
    }

    fn new(planner: &Entity<Planner>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let held = planner.read(cx);
        let overlays = held.overlays().clone();
        let (store, library) = (held.store().clone(), held.library().clone());
        let stored = held.draft().session.read(cx).content().details.clone();
        // Listed once: they grow with the Library, and hold what is typed here
        // as soon as it is saved.
        let records = store.read(cx).records();
        let defaults = records.defaults.clone().unwrap_or_default();
        let offered = records.plans.suggested_names(&defaults);
        let names = [
            (NameSlot::Presider, offered.presiders),
            (NameSlot::Location, offered.locations),
        ];
        let names = names.map(|(slot, offered)| {
            let choices = offered.into_iter().map(Choice::new).collect();
            let state = SelectionState::combobox(choices, None, window, cx);
            let state = state.accepting_new_values(cx);
            let shown = slot.of(&stored).clone().unwrap_or_default();
            state.set_text(shown.clone(), window, cx);
            NameField {
                state,
                seen: shown.clone().into(),
                shown,
            }
        });
        let spoken = languages().iter().map(|each| Choice::new(each.name()));
        let mut follow = vec![
            cx.observe_in(planner, window, |this: &mut Self, _, window, cx| {
                this.list_choirs(false, window, cx);
                this.say_saving(cx);
                cx.notify();
            }),
            cx.observe(&store, |this: &mut Self, _, cx| {
                this.count_masses(cx);
                cx.notify();
            }),
            cx.observe_in(&library, window, |this: &mut Self, _, window, cx| {
                this.list_choirs(true, window, cx);
            }),
        ];
        // A Combobox doesn't tell when the keyboard leaves it.
        let mut parts = HashMap::new();
        for slot in NameSlot::ALL {
            let handle = cx.focus_handle();
            let left = move |this: &mut Self, _, _: &mut Window, cx: &mut Context<Self>| {
                this.name_left(slot, cx);
            };
            follow.push(cx.on_focus_out(&handle, window, left));
            parts.insert(slot.key(), handle);
        }
        let mut details = Self {
            planner: planner.downgrade(),
            store,
            library,
            overlays,
            surface: 0,
            closed: false,
            says_failed: false,
            texts: Texts::default(),
            time_before: None,
            day: SelectionState::new(Vec::new(), None, cx),
            language: SelectionState::new(spoken.collect(), None, cx),
            choirs: Vec::new(),
            choir: SelectionState::new(Vec::new(), None, cx),
            names,
            masses: 0,
            marked: None,
            focus: cx.focus_handle(),
            parts,
            revealed: Rc::default(),
            _follow: follow,
        };
        details.list_choirs(true, window, cx);
        details.count_masses(cx);
        details
    }

    fn slideover(details: &Entity<Self>) -> Overlay {
        let (body, held, closed) = (details.clone(), details.clone(), details.clone());
        Overlay::slideover(TITLE)
            .description(AUTOSAVED)
            .body(move |environment, window, cx| {
                body.update(cx, |details, cx| details.body(environment, window, cx))
            })
            .hold_dismissal(move |window, cx| {
                let details = held.read(cx);
                let failed = details.save_failed(cx).then(|| SAVE_FAILED.to_owned());
                let Some(said) = details.time_unsaved(cx).or(failed) else {
                    return false;
                };
                Self::ask(&held, said, None, window, cx);
                true
            })
            .on_close(move |_, cx| {
                let details = closed.clone();
                // At once, for a way out that asks again whether this is up.
                details.update(cx, |details, _| details.closed = true);
                // It may close from inside the planner's own update.
                cx.defer(move |cx| {
                    let planner = details.update(cx, |details, cx| {
                        for slot in NameSlot::ALL {
                            details.name_typed(slot, cx);
                        }
                        details.planner.clone()
                    });
                    let _ = planner.update(cx, |planner, cx| {
                        planner.flush(cx);
                        planner.details_slideover = None;
                        cx.notify();
                    });
                });
            })
    }

    pub(super) fn close(details: &Entity<Self>, window: &mut Window, cx: &mut App) {
        let held = details.read(cx);
        let (host, surface) = (held.overlays.clone(), held.surface);
        host.close(surface, window, cx);
    }

    /// Whether the slideover stands in the way of `then`. With a time that isn't
    /// saved it asks, and runs `then` if the operator lets it go; else it closes.
    /// A save that failed is asked about by the page.
    pub(super) fn keep(
        details: &Entity<Self>,
        then: Then,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let held = details.read(cx);
        if held.closed {
            return false;
        }
        let unsaved = held.time_unsaved(cx);
        let asks = unsaved.is_some();
        match unsaved {
            Some(said) => Self::ask(details, said, Some(then), window, cx),
            None => Self::close(details, window, cx),
        }
        asks
    }

    /// Asks before the slideover closes. **Keep editing** holds the focus, so
    /// Enter loses nothing.
    fn ask(
        details: &Entity<Self>,
        said: String,
        then: Option<Then>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let host = details.read(cx).overlays.clone();
        if host.top(cx).as_deref() == Some(LEAVE_TITLE) {
            return;
        }
        let keep = cx.focus_handle().tab_stop(true);
        let details = details.clone();
        let dialog = Overlay::dialog(LEAVE_TITLE)
            .description(said)
            .primary("Keep editing", |_, _| {})
            .primary_focus(&keep)
            .secondary("Close anyway", move |window, cx| {
                let (details, then) = (details.clone(), then.clone());
                // After this dialog has gone, so focus goes back past it.
                window.defer(cx, move |window, cx| {
                    Self::close(&details, window, cx);
                    if let Some(then) = &then {
                        then(window, cx);
                    }
                });
            });
        host.open(dialog, window, cx);
    }

    /// What closing would lose, if anything.
    pub(super) fn unsaved(&self, cx: &App) -> Option<String> {
        self.time_unsaved(cx).filter(|_| !self.closed)
    }

    fn save_failed(&self, cx: &App) -> bool {
        let planner = self.planner.upgrade();
        planner.is_some_and(|planner| planner.read(cx).save_state(cx) == SaveState::CouldntSave)
    }

    /// Says under the title when a save failed, and when one went through again.
    fn say_saving(&mut self, cx: &mut Context<Self>) {
        let failed = self.save_failed(cx);
        if std::mem::replace(&mut self.says_failed, failed) == failed {
            return;
        }
        let said = match failed {
            true => NOT_SAVED,
            false => AUTOSAVED,
        };
        self.overlays.set_description(self.surface, said, cx);
        if failed {
            self.overlays.announce_status(said, cx);
        }
    }

    /// The time in its field, when that can be read.
    fn time_typed(&self, cx: &App) -> Option<CivilTime> {
        let input = self.texts.input(TextSlot::Time)?;
        CivilTime::from_typed(&input.value(cx)).ok()
    }

    /// Why the time field holds something other than the time of the Mass, and
    /// which time that keeps.
    fn time_unsaved(&self, cx: &App) -> Option<String> {
        let planner = self.planner.upgrade()?;
        let planner = planner.read(cx);
        if !planner.editable() {
            return None;
        }
        self.texts.input(TextSlot::Time)?;
        let now = planner.draft().session.read(cx).content().schedule.time;
        let kept = both_clocks(now);
        match self.time_typed(cx) {
            Some(typed) if typed == now => None,
            // Only a date that doesn't fit holds back a time that can be read.
            Some(_) => Some(format!(
                "The Mass stays at {kept}. The time you typed is saved only once you choose a \
                 date that fits the Celebration."
            )),
            None => Some(format!(
                "The Mass stays at {kept}, because the time you typed can\u{2019}t be read."
            )),
        }
    }

    /// Lists the Choirs in use and the one the Mass has. Without `again`, only
    /// when that one is not listed.
    fn list_choirs(&mut self, again: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(planner) = self.planner.upgrade() else {
            return;
        };
        let content = planner.read(cx).draft().session.read(cx).content();
        let own = content.details.choir;
        if !again && own.is_none_or(|own| self.choirs.contains(&own)) {
            return;
        }
        let library = self.library.read(cx).library();
        let listed = library
            .choirs()
            .filter(|choir| !choir.is_archived() || Some(choir.id()) == own);
        let mut choices = vec![Choice::new(NOT_ASSIGNED)];
        self.choirs.clear();
        for choir in listed {
            self.choirs.push(choir.id());
            choices.push(Choice::new(match choir.is_archived() {
                true => format!("{} \u{b7} Archived", choir.name()),
                false => choir.name().to_owned(),
            }));
        }
        self.choir.set_choices(choices, window, cx);
        cx.notify();
    }

    fn count_masses(&mut self, cx: &App) {
        let Some(planner) = self.planner.upgrade() else {
            return;
        };
        let plan = planner.read(cx).plan();
        let records = self.store.read(cx).records();
        let Ok(celebration) = records.plans.plan(plan).map(|plan| plan.celebration()) else {
            return;
        };
        let readable = records.plans.plans_of(celebration);
        let readable = readable.filter(|plan| !plan.archive_state().is_archived());
        let damaged = records.list.plans.damaged.iter();
        let damaged =
            damaged.filter(|plan| plan.celebration == Some(celebration) && !plan.archived);
        self.masses = readable.count() + damaged.count();
    }

    /// Changes this Mass at once, as its own step of Undo.
    fn choose(
        &self,
        change: impl FnOnce(&Planner, &App) -> Option<MassPlanContent>,
        cx: &mut Context<Self>,
    ) -> bool {
        let taken = self.planner.update(cx, |planner, cx| {
            let next = change(planner, cx);
            next.is_some_and(|next| planner.commit(next, RETRY_BEFORE_CHOICE, cx))
        });
        cx.notify();
        taken.unwrap_or(false)
    }

    /// Changes this Mass as something is typed, in that typing session's step.
    fn write(
        &self,
        change: impl FnOnce(&Planner, &App) -> Option<MassPlanContent>,
        cx: &mut Context<Self>,
    ) {
        let _ = self.planner.update(cx, |planner, cx| {
            if let Some(next) = change(planner, cx) {
                planner.draft().session.clone().update(cx, |session, cx| {
                    session.text_edited(|content| *content = next, cx);
                });
            }
        });
        cx.notify();
    }

    /// Holds the Mass on `date`, which is anticipated on the evening before, at
    /// the time in the field. That one may have waited for a date that fits.
    fn choose_day(&mut self, date: CivilDate, anticipated: bool, cx: &mut Context<Self>) {
        let typed = self.time_typed(cx);
        let taken = self.choose(
            |planner, cx| {
                let stored = planner.draft().session.read(cx).content().schedule.time;
                let schedule = Schedule {
                    date,
                    time: typed.unwrap_or(stored),
                    anticipated,
                };
                planner.changed_by(
                    |plans, plan, next| plans.reschedule(plan, next, schedule),
                    cx,
                )
            },
            cx,
        );
        if taken && typed.is_some() {
            self.texts.wrote(TextSlot::Time, None);
            self.time_before = None;
        }
    }

    fn choose_choir(&self, at: usize, cx: &mut Context<Self>) {
        let choir = at.checked_sub(1).and_then(|at| self.choirs.get(at));
        let choir = choir.copied();
        self.choose(
            |planner, cx| planner.with_details(|details| details.choir = choir, cx),
            cx,
        );
    }

    /// Says what changing to `language` does, and changes it when that is taken.
    fn ask_language(
        details: &Entity<Self>,
        language: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let held = details.read(cx);
        let Some(planner) = held.planner.upgrade() else {
            return;
        };
        let Some((marks, _)) = planner.read(cx).in_language(language, cx) else {
            return;
        };
        let host = held.overlays.clone();
        let details = details.clone();
        let dialog = Overlay::dialog(format!("Change the language to {language}?"))
            .description(marks.before())
            .primary("Change language", move |window, cx| {
                let taken = details.update(cx, |details, cx| {
                    details.change_language(language, marks, cx)
                });
                if !taken {
                    let details = details.clone();
                    window.defer(cx, move |window, cx| {
                        Self::ask_language(&details, language, window, cx);
                    });
                }
            })
            .secondary("Keep the language", |_, _| {});
        host.open(dialog, window, cx);
    }

    /// Changes the language, or answers false when that would no longer mark
    /// what was `said`.
    fn change_language(
        &mut self,
        language: &'static str,
        said: Marks,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(planner) = self.planner.upgrade() else {
            return true;
        };
        let held = planner.read(cx);
        let Some((marks, next)) = held.in_language(language, cx) else {
            let now = &held.draft().session.read(cx).content().language;
            let why = match (held.editable(), now == language) {
                (false, _) => {
                    "The language wasn\u{2019}t changed: this Mass can no longer be changed here."
                        .to_owned()
                }
                (true, true) => format!("This Mass is in {language} already."),
                (true, false) => "The language couldn\u{2019}t be changed.".to_owned(),
            };
            self.overlays.notify(Toast::failure(why), cx);
            return true;
        };
        if marks != said {
            return false;
        }
        if self.choose(|_, _| Some(next), cx) {
            let marked = match marks.named() {
                Some(named) => format!("Marked for review: {named}."),
                None => "No Reading or Psalm was marked for review.".to_owned(),
            };
            let said = format!("{marked} {UNDO_LANGUAGE}");
            self.overlays.announce_status(said, cx);
            self.marked = Some(Marked {
                language,
                said: marked,
                changes: planner.read(cx).change_count(cx),
            });
        }
        true
    }

    /// Takes what stands in a name field, blank for none.
    fn name_typed(&mut self, slot: NameSlot, cx: &mut Context<Self>) {
        let field = &mut self.names[slot as usize];
        let text = field.state.text(cx).unwrap_or_default();
        let typed = text.trim().to_owned();
        field.seen = text;
        if typed == field.shown {
            return;
        }
        field.shown.clone_from(&typed);
        let name = (!typed.is_empty()).then_some(typed);
        self.write(
            |planner, cx| planner.with_details(|details| *slot.of_mut(details) = name, cx),
            cx,
        );
    }

    /// The keyboard left a name field, which ends its typing session.
    fn name_left(&mut self, slot: NameSlot, cx: &mut Context<Self>) {
        self.name_typed(slot, cx);
        let _ = self.planner.update(cx, |planner, cx| planner.flush(cx));
    }

    /// Takes a name picked from the list, or its clearing, as a step of its own.
    fn name_picked(&mut self, slot: NameSlot, window: &mut Window, cx: &mut Context<Self>) {
        let field = &self.names[slot as usize];
        let text = field.state.text(cx).unwrap_or_default();
        let picked = text.trim().to_owned();
        if picked == field.shown {
            // The typed name was kept as it is.
            self.name_left(slot, cx);
            return;
        }
        let name = (!picked.is_empty()).then(|| picked.clone());
        let taken = self.choose(
            |planner, cx| planner.with_details(|details| *slot.of_mut(details) = name, cx),
            cx,
        );
        let field = &mut self.names[slot as usize];
        if taken {
            field.shown = picked;
            field.seen = text;
        } else {
            let shown = field.shown.clone();
            field.seen = shown.clone().into();
            field.state.set_text(shown, window, cx);
        }
    }

    /// Shows the stored names again when Undo or another session changed them,
    /// and takes what was typed since the last frame.
    fn follow_names(&mut self, stored: &PlanDetails, window: &mut Window, cx: &mut Context<Self>) {
        for slot in NameSlot::ALL {
            let stored = slot.of(stored).as_deref().unwrap_or_default();
            let field = &mut self.names[slot as usize];
            if field.shown != stored {
                field.shown = stored.to_owned();
                field.state.set_text(stored.to_owned(), window, cx);
                field.seen = stored.to_owned().into();
            } else if field.state.text(cx).unwrap_or_default() != field.seen {
                cx.defer_in(window, move |this, _, cx| this.name_typed(slot, cx));
            }
        }
    }

    /// Closes this and opens the editor of the Celebration, or says why that
    /// can't be opened.
    fn edit_celebration(
        details: &Entity<Self>,
        celebration: CelebrationId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let held = details.read(cx);
        if let Some(why) = held.store.read(cx).not_editable(celebration) {
            let overlays = held.overlays.clone();
            overlays.notify(Toast::failure(why), cx);
            return;
        }
        let planner = held.planner.clone();
        let then: Then = Rc::new(move |window, cx| {
            let planner = planner.clone();
            window.defer(cx, move |_, cx| {
                let _ = planner.update(cx, |_, cx| cx.emit(EditCelebration(celebration)));
            });
        });
        if !Self::keep(details, then.clone(), window, cx) {
            then(window, cx);
        }
    }

    /// What every field here is called, shown or edited.
    #[cfg(test)]
    pub(super) fn labels(&self, cx: &App) -> Vec<String> {
        let planner = self.planner.upgrade().expect("held").read(cx);
        let content = planner.draft().session.read(cx).content();
        let plans = planner.held().expect("read");
        let of = plans.plan(planner.plan()).expect("plan").celebration();
        let shared = Self::shared_lines(plans.celebration(of).expect("read").details());
        let own = self.own_lines(content, cx);
        let shown = shared.iter().chain(&own).map(|line| line.0.to_owned());
        let edited = self.parts.keys().map(|part| (*part).to_owned());
        shown.chain(edited).collect()
    }

    #[cfg(test)]
    pub(super) fn focus_text(&self, slot: TextSlot, window: &mut Window, cx: &mut App) {
        let input = self.texts.input(slot).expect("drawn");
        input.focus(window, cx);
    }

    #[cfg(test)]
    pub(super) fn text(&self, slot: TextSlot, cx: &App) -> String {
        self.texts.input(slot).expect("drawn").value(cx).to_string()
    }

    #[cfg(test)]
    pub(super) fn focus_name(&self, slot: NameSlot, window: &mut Window, cx: &mut App) {
        self.names[slot as usize].state.focus(window, cx);
    }

    #[cfg(test)]
    pub(super) fn name(&self, slot: NameSlot, cx: &App) -> String {
        let text = self.names[slot as usize].state.text(cx);
        text.unwrap_or_default().to_string()
    }
}

impl TextHost<TextSlot> for MassDetails {
    fn text_changed(&mut self, slot: TextSlot, cx: &mut Context<Self>) {
        let Some(typed) = self.texts.input(slot).map(|input| input.value(cx)) else {
            return;
        };
        let Some(planner) = self.planner.upgrade() else {
            return;
        };
        match slot {
            TextSlot::Time => {
                let content = planner.read(cx).draft().session.read(cx).content();
                let now = content.schedule;
                // Half a time leaves the Mass as this typing session found it.
                let before = *self.time_before.get_or_insert(now.time);
                let time = CivilTime::from_typed(&typed).unwrap_or(before);
                let schedule = Schedule { time, ..now };
                self.write(
                    |planner, cx| {
                        planner.changed_by(
                            |plans, plan, next| plans.reschedule(plan, next, schedule),
                            cx,
                        )
                    },
                    cx,
                );
            }
            TextSlot::Notes => {
                let notes = (!typed.trim().is_empty()).then(|| typed.to_string());
                self.write(
                    |planner, cx| planner.with_details(|details| details.notes = notes, cx),
                    cx,
                );
            }
        }
        // The input keeps what was typed, however it was stored.
        let content = planner.read(cx).draft().session.read(cx).content();
        let stored = slot.stored(content);
        self.texts.wrote(slot, Some(stored));
    }

    fn text_left(&mut self, slot: TextSlot, cx: &mut Context<Self>) {
        let refused = match slot {
            TextSlot::Time => self.time_unsaved(cx).is_some(),
            // Only spaces are no notes, so the area is left empty again.
            TextSlot::Notes => {
                let input = self.texts.input(slot);
                input.is_some_and(|input: Input| !input.value(cx).trim().is_empty())
            }
        };
        if !refused {
            self.texts.wrote(slot, None);
        }
        self.time_before = None;
        let _ = self.planner.update(cx, |planner, cx| planner.flush(cx));
        cx.notify();
    }
}

impl TextSlot {
    fn stored(self, content: &MassPlanContent) -> String {
        match self {
            Self::Time => content.schedule.time.to_string(),
            Self::Notes => content.details.notes.clone().unwrap_or_default(),
        }
    }
}

impl Planner {
    /// The working copy after `change`, when the Mass may be edited and that
    /// changes anything.
    fn changed_by(
        &self,
        change: impl FnOnce(&mut MassPlans, MassPlanId, RevisionId) -> Result<(), MassPlanError>,
        cx: &App,
    ) -> Option<MassPlanContent> {
        if !self.editable() {
            return None;
        }
        let content = self.draft().session.read(cx).content();
        let next = self.named(content, change, cx);
        next.filter(|next| next != content)
    }

    fn with_details(
        &self,
        change: impl FnOnce(&mut PlanDetails),
        cx: &App,
    ) -> Option<MassPlanContent> {
        let mut details = self.draft().session.read(cx).content().details.clone();
        change(&mut details);
        self.changed_by(
            |plans, plan, next| plans.edit_details(plan, next, details),
            cx,
        )
    }

    /// The working copy in `language`, and what that marks for review.
    fn in_language(&self, language: &str, cx: &App) -> Option<(Marks, MassPlanContent)> {
        let next = self.changed_by(
            |plans, plan, next| plans.change_language(plan, next, language),
            cx,
        )?;
        let before = self.draft().session.read(cx).content();
        let mut marks = Marks::default();
        let sections = next.sections.sections().iter();
        for item in sections.flat_map(|section| section.items()) {
            let count = match item.content() {
                ItemContent::Reading { .. } => &mut marks.readings,
                ItemContent::Psalm { .. } => &mut marks.psalms,
                _ => continue,
            };
            if !item.needs_review() {
                continue;
            }
            let was = before.sections.item(item.id());
            match was.is_some_and(|was| was.needs_review()) {
                true => marks.already += 1,
                false => *count += 1,
            }
        }
        Some((marks, next))
    }
}
