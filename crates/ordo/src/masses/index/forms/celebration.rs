//! **New Celebration** and **Edit details**: the date, the title and, when the
//! operator knows them, the season, color and kind of day (Decisions 84 and
//! 90). Nothing is guessed from the date.

use std::rc::Rc;

use domain::{
    civil::{CivilDate, TypedDateError},
    identity::{CelebrationId, HistorySessionId, RevisionId},
    mass_planning::{CelebrationDetails, LiturgicalColor, LiturgicalDay, Season},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, IntoElement, ParentElement,
    SharedString, Subscription, WeakEntity, Window, div, prelude::*,
};
use storage::StorageError;
use ui::{
    environment::UiEnvironment,
    overlay::Overlay,
    primitives::{
        Availability,
        field::{Field, FieldState},
        selection::{Choice, Select, SelectionState},
    },
    tokens,
};

use super::{
    super::{
        MassesIndex, MassesSource, model,
        store::{Flags, MassesStore, refusal},
    },
    Fields, Saving, Surface, changed, column, failure, group, hint, save, watch,
};
use crate::{masses::templates::cards, songs::store::fresh_entity};

pub(super) const SEASONS: [Season; 5] = [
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
/// The form holds the revision it opened on, so only opening it again helps.
const REOPEN: &str = "It has changed since. Close this and open it again.";

/// The Celebration being changed, as it was when the form opened.
#[derive(Clone)]
pub(in crate::masses::index) struct Before {
    pub id: CelebrationId,
    pub revision: RevisionId,
    pub details: CelebrationDetails,
}

/// What stands in the form's controls.
#[derive(Default, PartialEq)]
struct Typed {
    date: SharedString,
    title: SharedString,
    season: Option<usize>,
    color: Option<usize>,
    day: Option<usize>,
}

pub(in crate::masses::index) struct CelebrationForm {
    saving: Saving,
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
    _subscriptions: [Subscription; 2],
}

/// A list of `names` after **Not set**, showing the one at `chosen`.
pub(super) fn optional(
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

/// `error` as a sentence.
pub(super) fn refused_date(error: TypedDateError) -> SharedString {
    format!("{}.", model::capitalized(&error.to_string())).into()
}

/// The typed date and title of a Celebration, or what is still missing.
pub(super) fn named(
    date: &FieldState,
    title: &FieldState,
    cx: &App,
) -> Result<(CivilDate, String), SharedString> {
    let (date, title) = (date.value(cx), title.value(cx));
    let (date, title) = (date.trim(), title.trim());
    if date.is_empty() || title.is_empty() {
        return Err("Type a date and a title first".into());
    }
    let date = CivilDate::from_typed(date).map_err(refused_date)?;
    Ok((date, title.to_owned()))
}

/// The date and title fields of a Celebration, under `{id}-date` and
/// `{id}-title`, saying how the date is read.
pub(super) fn date_and_title(
    id: &str,
    date: &FieldState,
    title: &FieldState,
    today: Option<CivilDate>,
    environment: UiEnvironment,
    cx: &App,
) -> [Div; 2] {
    let surface = tokens::palette(environment.appearance()).surface;
    let written = date.value(cx);
    let said: SharedString = match CivilDate::from_typed(&written) {
        Ok(date) if today.is_some_and(|today| date < today) => {
            let date = model::day(date, true);
            format!("{date}, in the past, so it shows in History.").into()
        }
        Ok(date) => model::day(date, true).into(),
        Err(_) if written.trim().is_empty() => "Like 22 Nov 2026.".into(),
        Err(error) => refused_date(error),
    };
    let field = |part: &str, name: &'static str, state: &FieldState, example: &'static str| {
        let field = SharedString::from(format!("{id}-{part}-field"));
        let field = Field::new(field, name, state, environment)
            .placeholder(example)
            .on_surface(surface);
        let selector = format!("{id}-{part}");
        group(environment)
            .debug_selector(move || selector)
            .child(field)
    };
    [
        field("date", "Date", date, "22 Nov 2026").child(hint(said, environment)),
        field("title", "Title", title, "Christ the King"),
    ]
}

/// The value of `all` that `state` shows, if any.
pub(super) fn chosen<T: Copy>(all: &[T], state: &SelectionState, cx: &App) -> Option<T> {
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
            );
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
            // Without its weekday, which would be wrong once the day is edited.
            let shown = model::day(details.date, true);
            let shown = shown
                .split_once(' ')
                .map_or(shown.as_str(), |(_, date)| date);
            date.set_value(shown.to_owned(), window, cx);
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
        let subscriptions = watch([&date, &title], cx);
        let mut form = Self {
            saving: Saving::new(index, store, surface),
            editing,
            today,
            date,
            title,
            season,
            color,
            day,
            opened: Typed::default(),
            _subscriptions: subscriptions,
        };
        form.opened = form.controls(cx);
        form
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

    /// What would be saved, or what is still missing.
    fn details(&self, cx: &App) -> Result<CelebrationDetails, SharedString> {
        let (date, title) = named(&self.date, &self.title, cx)?;
        let before = self.editing.as_ref().map(|before| before.details.clone());
        let mut details = before.unwrap_or_else(|| CelebrationDetails::new(date, title.clone()));
        details.date = date;
        details.title = title;
        details.season = chosen(&SEASONS, &self.season, cx);
        details.color = chosen(&COLORS, &self.color, cx);
        details.day = chosen(&DAYS, &self.day, cx);
        Ok(details)
    }

    fn gate(&self, cx: &App) -> Availability {
        if self.saving.busy {
            return Availability::Disabled;
        }
        match self.details(cx) {
            Ok(_) => Availability::Available,
            Err(reason) => Availability::unavailable(reason),
        }
    }

    /// Saves, asking first when the change reaches Masses already planned.
    fn submit(&mut self, add_mass: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving.busy {
            return;
        }
        let Ok(details) = self.details(cx) else {
            return;
        };
        if let Some(before) = &self.editing {
            if before.details == details {
                self.saving.surface.close(window, cx);
                return;
            }
            let records = self.saving.store.read(cx).records();
            // An archived Mass is not in the Celebration's group.
            let readable = records.plans.plans_of(before.id);
            let readable = readable.filter(|plan| !plan.archive_state().is_archived());
            let damaged = records.list.plans.damaged.iter();
            let damaged =
                damaged.filter(|plan| plan.celebration == Some(before.id) && !plan.archived);
            let plans = readable.count() + damaged.count();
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
        self.saving.surface.host.open(overlay, window, cx);
    }

    fn save(
        &mut self,
        details: CelebrationDetails,
        add_mass: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving.busy {
            return;
        }
        let title = details.title.clone();
        let editing = self.editing.as_ref();
        let editing = editing.map(|before| (before.id, before.revision));
        // What each Mass had to check before the change.
        let records = self.saving.store.read(cx).records();
        let before = editing.map_or_else(Flags::default, |(id, _)| records.flags(id));
        let write = move |source: Rc<dyn MassesSource>| async move {
            let saved = match editing {
                None => source.create_celebration(details).await,
                Some((id, parent)) => {
                    let session = HistorySessionId::from_entity(fresh_entity());
                    source.save_celebration(id, details, session, parent).await
                }
            };
            let saved = saved.map_err(|error| match error {
                StorageError::StaleRevision { .. } => REOPEN.into(),
                error => refusal(error),
            });
            saved.map(|record| record.celebration.id())
        };
        let failed = format!("Couldn\u{2019}t save {title}.");
        let done = move |index: &mut MassesIndex,
                         id,
                         open,
                         window: &mut Window,
                         cx: &mut Context<MassesIndex>| {
            index.celebration_saved(id, &title, &before, open, window, cx);
            if add_mass && open {
                index.add_mass(id, None, window, cx);
            }
        };
        save(self, write, failed, done, window, cx);
    }

    fn render_form(&mut self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let surface = tokens::palette(environment.appearance()).surface;
        let select = |name: &'static str, id: &'static str, state: &SelectionState| {
            let weak = cx.weak_entity();
            let list = Select::new(id, name, state, environment)
                .on_surface(surface)
                .on_select(move |_, _, cx| {
                    let _ = weak.update(cx, changed);
                });
            div().debug_selector(move || id.into()).child(list)
        };
        let season = select("Season", "celebration-season", &self.season);
        let color = select("Liturgical color", "celebration-color", &self.color);
        let day = select("Kind of day", "celebration-day", &self.day);
        let [date, title] = date_and_title(
            "celebration",
            &self.date,
            &self.title,
            self.today,
            environment,
            cx,
        );
        column([&self.date, &self.title], environment, cx)
            .debug_selector(|| "celebration-form".into())
            .child(date)
            .child(title)
            .child(season)
            .child(color)
            .child(day)
            .children(failure(FAILED, &self.saving, environment))
            .into_any_element()
    }
}

impl Fields for CelebrationForm {
    fn typed(&self, cx: &App) -> bool {
        self.controls(cx) != self.opened
    }

    fn saving(&self) -> &Saving {
        &self.saving
    }

    fn saving_mut(&mut self) -> &mut Saving {
        &mut self.saving
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let add = self.editing.is_none();
        self.submit(add, window, cx);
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
