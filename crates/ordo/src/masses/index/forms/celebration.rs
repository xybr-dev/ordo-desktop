//! **New Celebration** and **Edit details**: the date, the title and, when the
//! operator knows them, the season, color and kind of day (Decisions 84 and
//! 90). Nothing is guessed from the date.

use std::rc::Rc;

use domain::{
    civil::CivilDate,
    identity::{CelebrationId, HistorySessionId, RevisionId},
    mass_planning::{CelebrationDetails, LiturgicalColor, LiturgicalDay, Season},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, KeyDownEvent, ParentElement,
    SharedString, Styled, Subscription, WeakEntity, Window, div, prelude::*, rgb,
};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, Toast},
    primitives::{
        Availability,
        field::{Field, FieldEvent, FieldState},
        selection::{Choice, Select, SelectionState},
    },
    tokens,
};

use super::{
    super::{
        MassesIndex, MassesSource, model,
        store::{Flags, MassesStore, refusal},
    },
    Fields, Surface, column, failure, group, hint,
};
use crate::{masses::templates::cards, songs::store::fresh_entity};

const SEASONS: [Season; 5] = [
    Season::Advent,
    Season::Christmas,
    Season::OrdinaryTime,
    Season::Lent,
    Season::Easter,
];
const COLORS: [LiturgicalColor; 7] = [
    LiturgicalColor::White,
    LiturgicalColor::Red,
    LiturgicalColor::Green,
    LiturgicalColor::Violet,
    LiturgicalColor::Rose,
    LiturgicalColor::Black,
    LiturgicalColor::Gold,
];
const DAYS: [LiturgicalDay; 4] = [
    LiturgicalDay::Sunday,
    LiturgicalDay::Solemnity,
    LiturgicalDay::Feast,
    LiturgicalDay::Weekday,
];
/// The first choice of the three optional lists.
const NOT_SET: &str = "Not set";
const FAILED: &str = "Couldn\u{2019}t save the Celebration";

/// The Celebration being changed, as it was when the form opened.
#[derive(Clone)]
pub(in crate::masses::index) struct Before {
    pub id: CelebrationId,
    pub revision: RevisionId,
    pub details: CelebrationDetails,
}

/// What stands in the form's controls.
#[derive(PartialEq)]
struct Typed {
    date: SharedString,
    title: SharedString,
    season: Option<usize>,
    color: Option<usize>,
    day: Option<usize>,
}

pub(in crate::masses::index) struct CelebrationForm {
    index: WeakEntity<MassesIndex>,
    store: Entity<MassesStore>,
    surface: Surface,
    /// `None` for a new Celebration.
    editing: Option<Before>,
    today: Option<CivilDate>,
    date: FieldState,
    title: FieldState,
    season: SelectionState,
    color: SelectionState,
    day: SelectionState,
    /// The controls as the form opened.
    opened: Typed,
    saving: bool,
    error: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

/// A list of `names` after **Not set**, showing the one at `chosen`.
fn optional(
    names: impl Iterator<Item = &'static str>,
    chosen: Option<usize>,
    cx: &mut App,
) -> SelectionState {
    let choices = std::iter::once(NOT_SET).chain(names).map(Choice::new);
    let at = chosen.map_or(0, |at| at + 1);
    SelectionState::new(choices.collect(), Some(at), cx)
}

/// Where `value` stands in `all`.
fn position<T: PartialEq>(all: &[T], value: T) -> Option<usize> {
    all.iter().position(|each| *each == value)
}

/// The value of `all` that `state` shows, if any.
fn chosen<T: Copy>(all: &[T], state: &SelectionState, cx: &App) -> Option<T> {
    let at = state.selected(cx)?.checked_sub(1)?;
    all.get(at).copied()
}

impl CelebrationForm {
    /// Opens the slideover, for a new Celebration or over `editing`.
    pub(in crate::masses::index) fn open(
        index: WeakEntity<MassesIndex>,
        store: Entity<MassesStore>,
        surface: Surface,
        editing: Option<Before>,
        today: Option<CivilDate>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let edit = editing.is_some();
        let kept = surface.clone();
        let form = cx.new(|cx| Self::new(index, store, kept, editing, today, window, cx));
        let body = form.clone();
        let (gate, submit) = (form.clone(), form.clone());
        let (title, description, primary) = match edit {
            true => (
                "Edit details",
                "Every Mass of this Celebration uses them.",
                "Save",
            ),
            false => (
                "New Celebration",
                "The Celebration comes first; its Masses hang under it.",
                "Next: add the Mass",
            ),
        };
        let mut overlay = Overlay::slideover(title)
            .description(description)
            .body(move |environment, _, cx| {
                body.update(cx, |form, cx| form.render_form(environment, cx))
            })
            .primary_gated(
                primary,
                move |cx| gate.read(cx).gate(cx),
                move |window, cx| {
                    submit.update(cx, |form, cx| form.submit(!edit, window, cx));
                },
            )
            .secondary("Cancel", |_, _| {});
        if !edit {
            let (gate, later) = (form.clone(), form.clone());
            overlay = overlay.leading_gated(
                "Do this later",
                move |cx| gate.read(cx).gate(cx),
                move |window, cx| {
                    later.update(cx, |form, cx| form.submit(false, window, cx));
                },
            );
        }
        surface.open(overlay, &form, window, cx);
        let date = form.read(cx).date.clone();
        date.focus(window, cx);
        form
    }

    fn new(
        index: WeakEntity<MassesIndex>,
        store: Entity<MassesStore>,
        surface: Surface,
        editing: Option<Before>,
        today: Option<CivilDate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let date = FieldState::new(window, cx);
        let title = FieldState::new(window, cx);
        let details = editing.as_ref().map(|before| &before.details);
        if let Some(details) = details {
            date.set_value(details.date.to_string(), window, cx);
            title.set_value(details.title.clone(), window, cx);
        }
        let season = details.and_then(|details| position(&SEASONS, details.season?));
        let color = details.and_then(|details| position(&COLORS, details.color?));
        let day = details.and_then(|details| position(&DAYS, details.day?));
        let season = optional(SEASONS.into_iter().map(cards::season_label), season, cx);
        let color = optional(
            COLORS.into_iter().map(|each| model::color(each).0),
            color,
            cx,
        );
        let day = optional(DAYS.into_iter().map(cards::day_label), day, cx);
        let subscriptions = [&date, &title].map(|field| {
            let weak = cx.weak_entity();
            field.subscribe(cx, move |event, cx| {
                if event == FieldEvent::Changed {
                    let _ = weak.update(cx, |form, cx| form.changed(cx));
                }
            })
        });
        let mut form = Self {
            index,
            store,
            surface,
            editing,
            today,
            date,
            title,
            season,
            color,
            day,
            opened: Typed {
                date: SharedString::default(),
                title: SharedString::default(),
                season: None,
                color: None,
                day: None,
            },
            saving: false,
            error: None,
            _subscriptions: subscriptions,
        };
        form.opened = form.controls(cx);
        form
    }

    pub(in crate::masses::index) fn surface(&self) -> &Surface {
        &self.surface
    }

    fn controls(&self, cx: &App) -> Typed {
        Typed {
            date: self.date.value(cx),
            title: self.title.value(cx),
            season: self.season.selected(cx),
            color: self.color.selected(cx),
            day: self.day.selected(cx),
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
    }

    /// What would be saved, or what is still missing.
    fn details(&self, cx: &App) -> Result<CelebrationDetails, &'static str> {
        let (date, title) = (self.date.value(cx), self.title.value(cx));
        let (date, title) = (date.trim(), title.trim());
        if date.is_empty() || title.is_empty() {
            return Err("Type a date and a title first");
        }
        let date = CivilDate::parse(date)
            .map_err(|_| "Type the date as year-month-day, like 2026-11-01")?;
        let before = self.editing.as_ref().map(|before| before.details.clone());
        let mut details = before.unwrap_or_else(|| CelebrationDetails::new(date, title));
        details.date = date;
        title.clone_into(&mut details.title);
        details.season = chosen(&SEASONS, &self.season, cx);
        details.color = chosen(&COLORS, &self.color, cx);
        details.day = chosen(&DAYS, &self.day, cx);
        Ok(details)
    }

    fn gate(&self, cx: &App) -> Availability {
        if self.saving {
            return Availability::Disabled;
        }
        match self.details(cx) {
            Ok(_) => Availability::Available,
            Err(reason) => Availability::unavailable(reason),
        }
    }

    /// Saves, asking first when the change reaches Masses already planned.
    fn submit(&mut self, add_mass: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Ok(details) = self.details(cx) else {
            return;
        };
        if let Some(before) = &self.editing {
            if before.details == details {
                self.surface.close(window, cx);
                return;
            }
            let records = self.store.read(cx).records();
            let damaged = records.list.plans.damaged.iter();
            let plans = records.plans.plans_of(before.id).count()
                + damaged
                    .filter(|plan| plan.celebration == Some(before.id))
                    .count();
            if plans > 0 {
                self.confirm(plans, details, window, cx);
                return;
            }
        }
        self.save(details, add_mass, window, cx);
    }

    fn confirm(
        &self,
        plans: usize,
        details: CelebrationDetails,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let masses = match plans {
            1 => "Its 1 Mass uses these details. It is not moved.".to_owned(),
            n => format!("Its {n} Masses use these details. None of them is moved."),
        };
        let form = cx.weak_entity();
        let overlay = Overlay::dialog("Save these details?")
            .description(masses)
            .primary("Save changes", move |window, cx| {
                let _ = form.update(cx, |form, cx| {
                    form.save(details.clone(), false, window, cx);
                });
            })
            .secondary("Keep editing", |_, _| {});
        self.surface.host.open(overlay, window, cx);
    }

    fn save(
        &mut self,
        details: CelebrationDetails,
        add_mass: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        self.saving = true;
        self.error = None;
        let title = details.title.clone();
        let editing = self.editing.as_ref();
        let editing = editing.map(|before| (before.id, before.revision));
        // What each Mass had to check before the change.
        let records = self.store.read(cx).records();
        let before = editing.map_or_else(Flags::default, |(id, _)| records.flags(id));
        let task = self.store.update(cx, |store, cx| {
            let save = move |source: Rc<dyn MassesSource>| async move {
                let saved = match editing {
                    None => source.create_celebration(details).await,
                    Some((id, parent)) => {
                        let session = HistorySessionId::from_entity(fresh_entity());
                        source.save_celebration(id, details, session, parent).await
                    }
                };
                saved.map(|record| record.celebration.id()).map_err(refusal)
            };
            store.submit(save, cx)
        });
        // Held, so a save that outlives the slideover is still reported.
        let form = cx.entity();
        window
            .spawn(cx, async move |cx| {
                let outcome = task.await;
                let _ = cx.update(|window, cx| {
                    form.update(cx, |form, cx| {
                        form.settle(outcome, title, before, add_mass, window, cx);
                    });
                });
            })
            .detach();
        cx.notify();
    }

    fn settle(
        &mut self,
        outcome: Result<CelebrationId, SharedString>,
        title: String,
        before: Flags,
        add_mass: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        let open = self.surface.is_open();
        match outcome {
            Ok(id) => {
                self.surface.close(window, cx);
                let _ = self.index.update(cx, |index, cx| {
                    index.celebration_saved(id, &title, &before, open, window, cx);
                    if add_mass && open {
                        index.add_mass(id, window, cx);
                    }
                });
            }
            Err(reason) if open => self.error = Some(reason),
            Err(reason) => {
                let failed = format!("Couldn\u{2019}t save {title}. {reason}");
                self.surface.host.notify(Toast::failure(failed), cx);
            }
        }
        cx.notify();
    }

    fn render_form(&mut self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let surface = tokens::palette(environment.appearance()).surface;
        let written = self.date.value(cx);
        let date_hint = match CivilDate::parse(written.trim()) {
            Ok(date) if self.today.is_some_and(|today| date < today) => format!(
                "{}, in the past, so it shows in History.",
                model::day(date, true)
            ),
            Ok(date) => model::day(date, true),
            Err(_) => "Year-month-day, like 2026-11-01.".to_owned(),
        };
        let select = |name: &'static str, id: &'static str, state: &SelectionState| {
            let weak = cx.weak_entity();
            let list = Select::new(id, name, state, environment)
                .on_surface(surface)
                .on_select(move |_, _, cx| {
                    let _ = weak.update(cx, |form, cx| form.changed(cx));
                });
            div().debug_selector(move || id.into()).child(list)
        };
        let season = select("Season", "celebration-season", &self.season);
        let color = select("Liturgical color", "celebration-color", &self.color);
        let day = select("Kind of day", "celebration-day", &self.day);
        column(environment)
            .debug_selector(|| "celebration-form".into())
            .on_key_down(cx.listener(|form, event: &KeyDownEvent, window, cx| {
                // Enter in a field does what the primary action does.
                let typing = [&form.date, &form.title]
                    .iter()
                    .any(|field| field.focus_handle(cx).is_focused(window));
                let enter = event.keystroke.key == "enter" && !event.keystroke.modifiers.modified();
                if enter && typing {
                    let add = form.editing.is_none();
                    form.submit(add, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                group(environment)
                    .debug_selector(|| "celebration-date".into())
                    .child(
                        Field::new("celebration-date-field", "Date", &self.date, environment)
                            .placeholder("2026-11-01")
                            .on_surface(surface),
                    )
                    .child(hint(date_hint, environment)),
            )
            .child(
                div().debug_selector(|| "celebration-title".into()).child(
                    Field::new("celebration-title-field", "Title", &self.title, environment)
                        .placeholder("Christ the King")
                        .on_surface(surface),
                ),
            )
            .child(season)
            .child(color)
            .child(day)
            .children(failure(FAILED, self.error.clone(), environment))
            .into_any_element()
    }
}

impl Fields for CelebrationForm {
    fn typed(&self, cx: &App) -> bool {
        self.controls(cx) != self.opened
    }

    fn saving(&self) -> bool {
        self.saving
    }

    fn unsaved(&self) -> String {
        match &self.editing {
            Some(before) => format!(
                "Your changes to {} aren\u{2019}t saved.",
                before.details.title
            ),
            None => "The new Celebration isn\u{2019}t saved.".to_owned(),
        }
    }
}
