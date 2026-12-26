//! **New Celebration** and **Edit details**: the date, the title and, when the
//! operator knows them, the season, color, kind of day and tags (Decisions 84
//! and 90). Nothing is guessed from the date. A change that affects a Mass is
//! reviewed before it is saved (Decision 82).

use std::{cell::Cell, rc::Rc};

use domain::{
    civil::{CivilDate, TypedDateError},
    identity::{CelebrationId, HistorySessionId, RevisionId},
    mass_planning::{CelebrationDetails, LiturgicalColor, LiturgicalDay, MassPlanError, Season},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, IntoElement, ParentElement,
    SharedString, Subscription, Task, WeakEntity, Window, div, prelude::*, px,
};
use storage::StorageError;
use ui::{
    assets::icon,
    environment::UiEnvironment,
    overlay::{Overlay, Toast},
    primitives::{
        Availability,
        button::Button,
        field::{Field, FieldState},
        selection::{Choice, Select, SelectionState},
    },
    tokens,
};

use super::{
    super::{
        MassesIndex, MassesSource, clock, model,
        store::{CHANGED, MassesStore, UNREADABLE, read, refusal, refused_plan},
    },
    Fields, Saving, Surface, changed, column, failure, group, hint,
    review::Reviewed,
    save, watch,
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
const NO_DATE: &str = "This computer\u{2019}s date can\u{2019}t be read.";
const REPEATED: &str = "The Celebration has that tag already.";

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
    tags: Vec<String>,
    /// The tag being typed, not added yet.
    tag: SharedString,
}

impl Typed {
    /// The controls that show `details`.
    fn of(details: &CelebrationDetails) -> Self {
        // Without its weekday, which would be wrong once the day is edited.
        let shown = model::day(details.date, true);
        let shown = shown
            .split_once(' ')
            .map_or(shown.as_str(), |(_, date)| date);
        // After **Not set**.
        let at = |at: Option<usize>| Some(at.map_or(0, |at| at + 1));
        Self {
            date: shown.to_owned().into(),
            title: details.title.clone().into(),
            season: at(details.season.and_then(|each| position(&SEASONS, each))),
            color: at(details.color.and_then(|each| position(&COLORS, each))),
            day: at(details.day.and_then(|each| position(&DAYS, each))),
            tags: details.tags.clone(),
            tag: SharedString::default(),
        }
    }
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
    tags: Vec<String>,
    tag: FieldState,
    /// The controls that show what is stored.
    opened: Typed,
    /// The review last asked about.
    reviewed: Option<Reviewed>,
    /// Works out what readiness says before and after.
    comparing: Option<Task<()>>,
    /// Keeps that up to date.
    following: Option<Subscription>,
    /// The last save was refused because something had changed.
    stale: Rc<Cell<bool>>,
    _subscriptions: [Subscription; 3],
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
        let tag = FieldState::new(window, cx);
        let season = optional(SEASONS.into_iter().map(cards::season_label), None, cx);
        let color = COLORS.into_iter().map(|each| model::color(each).0);
        let color = optional(color, None, cx);
        let day = optional(DAYS.into_iter().map(cards::day_label), None, cx);
        let subscriptions = watch([&date, &title, &tag], cx);
        let stored = editing.as_ref().map(|before| Typed::of(&before.details));
        let mut form = Self {
            saving: Saving::new(index, store, surface),
            editing,
            today,
            date,
            title,
            season,
            color,
            day,
            tags: Vec::new(),
            tag,
            opened: Typed::default(),
            reviewed: None,
            comparing: None,
            following: None,
            stale: Rc::default(),
            _subscriptions: subscriptions,
        };
        if let Some(stored) = &stored {
            form.show(stored, window, cx);
        }
        form.opened = form.controls(cx);
        form
    }

    /// Puts `typed` into the controls.
    fn show(&mut self, typed: &Typed, window: &mut Window, cx: &mut Context<Self>) {
        self.date.set_value(typed.date.clone(), window, cx);
        self.title.set_value(typed.title.clone(), window, cx);
        self.tag.set_value(typed.tag.clone(), window, cx);
        self.tags.clone_from(&typed.tags);
        for (state, at) in [
            (&self.season, typed.season),
            (&self.color, typed.color),
            (&self.day, typed.day),
        ] {
            state.select(at.unwrap_or(0), cx);
        }
    }

    fn controls(&self, cx: &App) -> Typed {
        Typed {
            date: self.date.value(cx),
            title: self.title.value(cx),
            season: self.season.selected(cx),
            color: self.color.selected(cx),
            day: self.day.selected(cx),
            tags: self.tags.clone(),
            tag: self.tag.value(cx),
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
        details.tags.clone_from(&self.tags);
        // One still in its field is meant to be saved too.
        let tag = self.tag.value(cx);
        if !tag.trim().is_empty() {
            details.add_tag(&tag).map_err(|_| REPEATED)?;
        }
        Ok(details)
    }

    /// Adds the tag in its field, unless the Celebration has it.
    fn add_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.tag.value(cx);
        if CelebrationDetails::check_tag(&self.tags, &typed).is_ok() {
            self.tags.push(typed.trim().to_owned());
            self.tag.set_value("", window, cx);
        }
        self.tag.focus(window, cx);
        changed(self, cx);
    }

    /// The keyboard goes to the field, because the button goes with its tag.
    fn remove_tag(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.tags.retain(|held| held != tag);
        self.tag.focus(window, cx);
        changed(self, cx);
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

    /// Saves, showing first what the change does when it affects a Mass.
    fn submit(&mut self, add_mass: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving.busy {
            return;
        }
        let Ok(details) = self.details(cx) else {
            return;
        };
        match &self.editing {
            None => self.save_new(details, add_mass, window, cx),
            Some(before) if before.details == details => self.saving.surface.close(window, cx),
            Some(_) => self.review(false, window, cx),
        }
    }

    /// Reviews what is staged over what is stored now. It is saved at once when
    /// it affects no Mass, but not when it is reviewed `again`.
    fn review(&mut self, again: bool, window: &mut Window, cx: &mut Context<Self>) {
        let reviewed = match self.catch_up(window, cx) {
            Err(why) => Err(why),
            Ok(caught) if again || caught => {
                let reviewed = self.reviewed(cx);
                reviewed.map(|reviewed| reviewed.map(Reviewed::made_again))
            }
            Ok(_) => self.reviewed(cx),
        };
        match reviewed {
            Err(why) => {
                self.saving.error = Some(why);
                self.saving.unseen.set(true);
                cx.notify();
            }
            Ok(None) => {
                let said = "Nothing was left to save: the Celebration already says this.";
                let toast = Toast::confirmation(said);
                self.saving.surface.host.notify(toast, cx);
                self.saving.surface.close(window, cx);
            }
            Ok(Some(reviewed)) => {
                let asks = reviewed.asks();
                self.reviewed = Some(reviewed);
                match asks {
                    true => self.ask(window, cx),
                    false => self.save_reviewed(window, cx),
                }
            }
        }
    }

    /// Puts what is staged over what someone else saved meanwhile, field by
    /// field; whether there was anything.
    fn catch_up(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<bool, SharedString> {
        let staged = self.details(cx)?;
        let Some(before) = &self.editing else {
            return Ok(false);
        };
        let records = self.saving.store.read(cx).records();
        let current = records.plans.celebration(before.id).map_err(refused_plan)?;
        if current.revision() == before.revision {
            return Ok(false);
        }
        let current = Before {
            id: before.id,
            revision: current.revision(),
            details: current.details().clone(),
        };
        let merged = staged.rebased(&before.details, &current.details);
        self.opened = Typed::of(&current.details);
        self.editing = Some(current);
        self.show(&Typed::of(&merged), window, cx);
        Ok(true)
    }

    /// What saving does; `None` when nothing is left to save.
    fn reviewed(&self, cx: &App) -> Result<Option<Reviewed>, SharedString> {
        let details = self.details(cx)?;
        let Some(before) = &self.editing else {
            return Ok(None);
        };
        if before.details == details {
            return Ok(None);
        }
        let today = self.today_now(cx).ok_or(NO_DATE)?;
        let index = self.saving.index.upgrade();
        let listing = index.and_then(|index| index.read(cx).listing(cx));
        let records = self.saving.store.read(cx).records();
        Reviewed::new(records, listing.as_deref(), before, details, today).map(Some)
    }

    /// Today's date, which may not be the one the form opened on.
    fn today_now(&self, cx: &App) -> Option<CivilDate> {
        let index = self.saving.index.upgrade()?;
        clock::today(index.read(cx).clock.now())
    }

    /// Shows the review, with the one button that saves.
    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reviewed) = &self.reviewed else {
            return;
        };
        let summary = reviewed.summary();
        if let Some(index) = self.saving.index.upgrade() {
            index.update(cx, |index, cx| index.measure_also(&reviewed.plans(), cx));
            let readiness = index.read(cx).readiness.clone();
            self.following = Some(cx.observe(&readiness, |form, _, cx| form.compare(cx)));
        }
        self.compare(cx);
        let (body, form, closed) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let overlay = Overlay::dialog("Save these details?")
            .description(summary)
            .body(move |environment, _, cx| {
                let drawn = body.read_with(cx, |form, _| {
                    let reviewed = form.reviewed.as_ref();
                    reviewed.map(|reviewed| reviewed.render(environment))
                });
                let drawn = drawn.ok().flatten();
                drawn.unwrap_or_else(|| div().into_any_element())
            })
            .primary("Save changes", move |window, cx| {
                let _ = form.update(cx, |form, cx| form.save_reviewed(window, cx));
            })
            .secondary("Keep editing", |_, _| {})
            .on_close(move |_, cx| {
                let _ = closed.update(cx, |form, _| {
                    form.following = None;
                    form.comparing = None;
                });
            });
        self.saving.surface.host.open(overlay, window, cx);
    }

    /// Asks what readiness says before and after the change.
    fn compare(&mut self, cx: &mut Context<Self>) {
        let (Some(reviewed), Some(index)) = (&self.reviewed, self.saving.index.upgrade()) else {
            return;
        };
        let readiness = index.read(cx).readiness.read(cx);
        let asked = readiness.compare(reviewed.review.clone(), cx);
        self.comparing = asked.map(|asked| {
            cx.spawn(async move |form, cx| {
                let known = asked.await;
                let _ = form.update(cx, |form, cx| {
                    if let Some(reviewed) = &mut form.reviewed {
                        reviewed.set_readiness(known);
                    }
                    cx.notify();
                });
            })
        });
    }

    fn save_new(
        &mut self,
        details: CelebrationDetails,
        add_mass: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = details.title.clone();
        let write = move |source: Rc<dyn MassesSource>| async move {
            let saved = source.create_celebration(details).await;
            saved.map(|record| record.celebration.id()).map_err(refusal)
        };
        let failed = format!("Couldn\u{2019}t save {title}.");
        let done = move |index: &mut MassesIndex,
                         id,
                         open,
                         window: &mut Window,
                         cx: &mut Context<MassesIndex>| {
            index.celebration_saved(id, format!("Saved {title}."), open, window, cx);
            if add_mass && open {
                index.add_mass(id, None, window, cx);
            }
        };
        save(self, write, failed, done, window, cx);
    }

    /// Saves what was reviewed, unless the review would say something else now.
    fn save_reviewed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(before), Some(reviewed)) = (&self.editing, &self.reviewed) else {
            return;
        };
        if self.saving.busy {
            return;
        }
        let review = reviewed.review.clone();
        let today = self.today_now(cx);
        let title = review.details.title.clone();
        let said = match reviewed.asks() {
            true => format!("Saved {title}."),
            false => format!("Saved {title}. No Mass changes."),
        };
        let undone = before.details.clone();
        let stale = self.stale.clone();
        stale.set(false);
        let write = move |source: Rc<dyn MassesSource>| async move {
            let (id, details) = (review.celebration, review.details.clone());
            let fresh = read(source.as_ref()).await.map_err(|_| UNREADABLE)?;
            let now = today.map(|today| {
                let plans = &fresh.plans;
                plans.review_celebration(id, details.clone(), today)
            });
            if now != Some(Ok(review.clone())) {
                stale.set(true);
                return Err(CHANGED.into());
            }
            let session = HistorySessionId::from_entity(fresh_entity());
            let saved = source.save_celebration(id, details, session, review.revision);
            let saved = saved.await.map_err(|error| {
                stale.set(matches!(error, StorageError::StaleRevision { .. }));
                refusal(error)
            })?;
            Ok((id, saved.celebration.revision()))
        };
        let failed = format!("Couldn\u{2019}t save {title}.");
        let done = move |index: &mut MassesIndex,
                         (id, revision),
                         open,
                         window: &mut Window,
                         cx: &mut Context<MassesIndex>| {
            index.celebration_saved(id, said, open, window, cx);
            index.celebration_changed(id, revision, undone, cx);
        };
        save(self, write, failed, done, window, cx);
    }

    /// The tags, each with what removes it, and the field that adds one.
    fn tags_part(&self, surface: u32, environment: UiEnvironment, cx: &mut Context<Self>) -> Div {
        let gap = px(environment
            .preferences()
            .scale
            .apply(tokens::spacing::RELATED));
        let row = || div().flex().flex_wrap().items_end().gap(gap);
        let held = self.tags.iter().map(|tag| {
            let (weak, removed) = (cx.weak_entity(), tag.clone());
            let id = SharedString::from(format!("celebration-tag-{tag}"));
            let selector = id.to_string();
            let remove = Button::new(id, tag.clone(), environment)
                .name(format!("Remove the tag {tag}"))
                .icon(icon::X)
                .icon_trailing()
                .on_surface(surface)
                .on_activate(move |window, cx| {
                    let _ = weak.update(cx, |form, cx| form.remove_tag(&removed, window, cx));
                });
            div().debug_selector(move || selector).child(remove)
        });
        let typed = self.tag.value(cx);
        let repeated = CelebrationDetails::check_tag(&self.tags, &typed);
        let repeated = repeated == Err(MassPlanError::DuplicateTag);
        let weak = cx.weak_entity();
        let add = Button::new("celebration-tag-add", "Add tag", environment)
            .on_surface(surface)
            .availability(match typed.trim().is_empty() {
                true => Availability::Disabled,
                false => Availability::Available,
            })
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |form, cx| form.add_tag(window, cx));
            });
        let field = Field::new("celebration-tag-field", "New tag", &self.tag, environment)
            .on_surface(surface);
        let said = match (repeated, self.tags.is_empty()) {
            (true, _) => REPEATED,
            (false, true) => "No tags yet. A tag is a word of the parish\u{2019}s own.",
            (false, false) => "Press a tag to remove it.",
        };
        group(environment)
            .debug_selector(|| "celebration-tags".into())
            .child("Tags")
            .children((!self.tags.is_empty()).then(|| row().children(held)))
            .child(row().child(field).child(add))
            .child(
                hint(said, environment)
                    .debug_selector(move || format!("celebration-tag-said-{said}")),
            )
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
        let tags = self.tags_part(surface, environment, cx);
        column([&self.date, &self.title, &self.tag], environment, cx)
            .debug_selector(|| "celebration-form".into())
            .child(date)
            .child(title)
            .child(season)
            .child(color)
            .child(day)
            .child(tags)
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
        let tagging = self.tag.focus_handle(cx).is_focused(window);
        if tagging && !self.tag.value(cx).trim().is_empty() {
            self.add_tag(window, cx);
            return;
        }
        let add = self.editing.is_none();
        self.submit(add, window, cx);
    }

    /// What changed meanwhile is reviewed again under what is staged, but not
    /// over a Presenter.
    fn refused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.saving.index.upgrade();
        let presenting = index.is_some_and(|index| index.read(cx).presenting);
        if self.stale.take() && !presenting {
            self.saving.error = None;
            self.review(true, window, cx);
        }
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
