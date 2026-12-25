//! **Reuse for another Celebration**: several plans of one Celebration, each
//! with a new date and time, into an upcoming Celebration or a new one, in one
//! write (Decisions 36, 74 and 288).

use std::{collections::BTreeMap, rc::Rc};

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{CelebrationId, MassPlanId, RevisionId},
    mass_planning::{CelebrationDetails, NewValue, ReuseTarget, Season},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement,
    SharedString, Styled, Subscription, WeakEntity, Window, div, prelude::*, rgb,
};
use storage::{MadeInStep, MassPlanReuse, ReuseInto};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    overlay::Overlay,
    primitives::{
        Availability,
        button::Button,
        field::FieldState,
        radio::{RadioGroup, RadioOption},
        selection::{Choice, Select, SelectionState},
    },
    tokens,
};

use super::{
    super::{
        MassesIndex, MassesSource,
        model::{self, Key},
        store::{MassesStore, Records, UNREADABLE, read, reuse_refusal},
    },
    Fields, Saving, Surface,
    celebration::{SEASONS, chosen, date_and_title, named, optional},
    changed, column,
    copy::{self, Shown},
    failure, group, hint, save,
    summary::{self, Summary},
    watch,
    when::{Reach, When},
};
use crate::{masses::templates::cards, songs::LibraryStore, songs::store::fresh_entity};

const TITLE: &str = "Reuse for another Celebration";
const FAILED: &str = "Couldn\u{2019}t reuse the plans";
const NEW: &str = "A new Celebration";
const EXISTING: &str = "An upcoming Celebration";

/// One plan of the source Celebration.
struct Row {
    shown: Shown,
    ticked: bool,
    /// The source's time as the field was filled with it.
    filled: SharedString,
    when: When,
    _typed: [Subscription; 1],
}

/// What stands in the form's controls.
#[derive(Default, PartialEq)]
struct Typed {
    rows: Vec<(bool, Option<usize>, bool, SharedString)>,
    into: Option<usize>,
    target: Option<usize>,
    date: SharedString,
    title: SharedString,
    season: Option<usize>,
}

/// What a preview was worked out from.
#[derive(PartialEq)]
struct Previewed {
    plans: Vec<(MassPlanId, RevisionId)>,
    target: Option<(CelebrationId, RevisionId)>,
    /// Of a new Celebration, what the copies depend on.
    new: Option<(CivilDate, Option<Season>)>,
}

pub(in crate::masses::index) struct ReuseForm {
    saving: Saving,
    library: Entity<LibraryStore>,
    today: CivilDate,
    source: CelebrationId,
    title: String,
    rows: Vec<Row>,
    into: SelectionState,
    /// The upcoming Celebrations offered, with the revision shown of each.
    targets: Vec<(CelebrationId, RevisionId)>,
    target: SelectionState,
    date: FieldState,
    name: FieldState,
    season: SelectionState,
    preview: Option<(Previewed, Vec<(MassPlanId, Summary)>)>,
    /// The controls as the form opened.
    opened: Typed,
    _subscriptions: [Subscription; 2],
}

/// The target, each new plan with what it holds, and what Undo takes back.
pub(super) type Reused = (CelebrationId, Vec<(MassPlanId, Summary)>, MadeInStep);

/// What the list of upcoming Celebrations says of one.
fn target_label(records: &Records, id: CelebrationId) -> Choice {
    let Ok(found) = records.plans.celebration(id) else {
        return Choice::new("A Celebration that is gone");
    };
    let details = found.details();
    let day = model::day(details.date, true);
    let mut said = format!("{} \u{b7} {day}", details.title);
    match records.plans.plans_of(id).count() {
        0 => {}
        1 => said.push_str(" \u{b7} 1 Mass already"),
        n => said.push_str(&format!(" \u{b7} {n} Masses already")),
    }
    Choice::new(said)
}

/// Refuses a target that changed since it was shown and writes every copy or
/// none; storage refuses a source that changed. `names` is what sentences call
/// each source.
pub(super) async fn reuse(
    source: Rc<dyn MassesSource>,
    into: ReuseInto,
    target: Option<(CelebrationId, RevisionId)>,
    names: BTreeMap<MassPlanId, String>,
    plans: Vec<MassPlanReuse>,
) -> Result<Reused, SharedString> {
    if let Some((id, revision)) = target {
        let records = read(source.as_ref()).await.map_err(|_| UNREADABLE)?;
        copy::same_celebration(&records, id, revision)?;
    }
    let done = source.reuse(into, plans).await;
    let done = done.map_err(|error| reuse_refusal(error, &names))?;
    let made = done.plans.iter();
    let made =
        made.map(|(record, summary)| (record.plan.id(), summary::reused(&record.plan, summary)));
    Ok((done.celebration.celebration.id(), made.collect(), done.made))
}

impl ReuseForm {
    /// Opens the slideover for the plans of `celebration`, with `only` chosen
    /// when given and all of them else.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::masses::index) fn open(
        index: WeakEntity<MassesIndex>,
        store: Entity<MassesStore>,
        library: &Entity<LibraryStore>,
        surface: Surface,
        celebration: CelebrationId,
        only: Option<MassPlanId>,
        today: CivilDate,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let found = store
            .read(cx)
            .records()
            .plans
            .celebration(celebration)
            .ok()?;
        let details = found.details();
        let described = format!(
            "From {} \u{b7} {}",
            details.title,
            model::day(details.date, true)
        );
        let saving = Saving::new(index, store, surface.clone());
        let form = cx.new(|cx| Self::new(saving, library, celebration, only, today, window, cx));
        let body = form.clone();
        let (gate, submit, named) = (form.clone(), form.clone(), form.clone());
        let overlay = Overlay::slideover(TITLE)
            .description(described)
            .body(move |environment, window, cx| {
                body.update(cx, |form, cx| form.render_form(environment, window, cx))
            })
            .primary_gated(
                "Reuse plans",
                move |cx| gate.read(cx).gate(cx),
                move |window, cx| {
                    submit.update(cx, |form, cx| form.submit(window, cx));
                },
            )
            .primary_named(move |cx| {
                let ticked = named.read(cx).ticked().count();
                match ticked {
                    1 => "Reuse 1 plan".into(),
                    n => format!("Reuse {n} plans").into(),
                }
            });
        surface.open(overlay, &form, window, cx);
        let first = form.read(cx).rows.iter().find(|row| row.ticked);
        if let Some(time) = first.map(|row| row.when.time.clone()) {
            time.focus(window, cx);
        }
        Some(form)
    }

    fn new(
        saving: Saving,
        library: &Entity<LibraryStore>,
        source: CelebrationId,
        only: Option<MassPlanId>,
        today: CivilDate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let records = saving.store.read(cx).records();
        let title = records.plans.celebration(source);
        let title = title.map_or_else(|_| String::new(), |found| found.details().title.clone());
        let mut upcoming: Vec<_> = records
            .plans
            .celebrations()
            .filter(|each| each.id() != source && !each.archive_state().is_archived())
            .filter(|each| each.details().date >= today)
            .collect();
        upcoming.sort_by_key(|each| (each.details().date, each.id()));
        let empty = upcoming
            .iter()
            .position(|each| records.plans.plans_of(each.id()).next().is_none());
        let at = empty.or((!upcoming.is_empty()).then_some(0));
        let targets: Vec<_> = upcoming
            .iter()
            .map(|each| (each.id(), each.revision()))
            .collect();
        let named: Vec<Choice> = targets
            .iter()
            .map(|(id, _)| target_label(records, *id))
            .collect();
        let date = at
            .and_then(|at| upcoming.get(at))
            .map(|each| each.details().date);
        let found: Vec<_> = copy::here(records, source)
            .map(|plan| {
                let shown = Shown {
                    id: plan.id(),
                    revision: plan.revision(),
                };
                (shown, plan.schedule())
            })
            .collect();
        let rows = found
            .into_iter()
            .map(|(shown, schedule)| {
                let ticked = only.is_none_or(|only| only == shown.id);
                let when = When::new(date, schedule.anticipated, window, cx);
                let filled = SharedString::from(schedule.time.to_string());
                when.time.set_value(filled.clone(), window, cx);
                let typed = watch([&when.time], cx);
                Row {
                    shown,
                    ticked,
                    filled,
                    when,
                    _typed: typed,
                }
            })
            .collect();
        let none = Availability::unavailable("No other upcoming Celebration");
        let existing = Choice::new(EXISTING);
        let existing = match targets.is_empty() {
            true => existing.availability(none),
            false => existing,
        };
        let into = usize::from(targets.is_empty());
        let into = SelectionState::new(vec![existing, Choice::new(NEW)], Some(into), cx);
        let target = SelectionState::new(named, at, cx);
        let field = FieldState::new(window, cx);
        let name = FieldState::new(window, cx);
        let season = optional(SEASONS.into_iter().map(cards::season_label), None, cx);
        let subscriptions = watch([&field, &name], cx);
        let mut form = Self {
            saving,
            library: library.clone(),
            today,
            source,
            title,
            rows,
            into,
            targets,
            target,
            date: field,
            name,
            season,
            preview: None,
            opened: Typed::default(),
            _subscriptions: subscriptions,
        };
        form.opened = form.controls(cx);
        form
    }

    /// Takes a new Celebration and puts the keyboard in its date, for a test.
    #[cfg(test)]
    pub(in crate::masses::index) fn begin_new(&self, window: &mut Window, cx: &mut App) {
        self.into.select(1, cx);
        self.date.focus(window, cx);
    }

    fn controls(&self, cx: &App) -> Typed {
        Typed {
            rows: self
                .rows
                .iter()
                .map(|row| {
                    let when = &row.when;
                    (
                        row.ticked,
                        when.chosen_day(cx),
                        when.anticipated(),
                        when.time.value(cx),
                    )
                })
                .collect(),
            into: self.into.selected(cx),
            target: self.target.selected(cx),
            date: self.date.value(cx),
            title: self.name.value(cx),
            season: self.season.selected(cx),
        }
    }

    fn ticked(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| row.ticked)
    }

    fn making_new(&self, cx: &App) -> bool {
        self.into.selected(cx) == Some(1)
    }

    /// The upcoming Celebration chosen, when that is the kind of target.
    fn existing(&self, cx: &App) -> Option<(CelebrationId, RevisionId)> {
        if self.making_new(cx) {
            return None;
        }
        let at = self.target.selected(cx)?;
        self.targets.get(at).copied()
    }

    /// The new Celebration as typed, or what is still missing.
    fn details(&self, cx: &App) -> Result<CelebrationDetails, SharedString> {
        let (date, title) = named(&self.date, &self.name, cx)?;
        let mut details = CelebrationDetails::new(date, title);
        details.season = chosen(&SEASONS, &self.season, cx);
        Ok(details)
    }

    /// What sentences call a row's plan.
    fn called(&self, row: &Row, cx: &App) -> String {
        let names = copy::listing(&self.saving.store, &self.library, self.today, cx);
        names.name(Key::Plan(row.shown.id))
    }

    fn target_date(&self, cx: &App) -> Option<CivilDate> {
        if self.making_new(cx) {
            return CivilDate::from_typed(&self.date.value(cx)).ok();
        }
        let (id, _) = self.existing(cx)?;
        let records = self.saving.store.read(cx).records();
        let found = records.plans.celebration(id).ok()?;
        Some(found.details().date)
    }

    /// Offers each plan the dates of the target now chosen.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let date = self.target_date(cx);
        for row in &mut self.rows {
            row.when.set_date(date, window, cx);
        }
    }

    fn gate(&self, cx: &App) -> Availability {
        if self.saving.busy {
            return Availability::Disabled;
        }
        if self.ticked().next().is_none() {
            return Availability::unavailable("Choose at least one plan");
        }
        if self.making_new(cx) {
            if let Err(reason) = self.details(cx) {
                return Availability::unavailable(reason);
            }
        } else if self.existing(cx).is_none() {
            return Availability::unavailable("Choose a Celebration");
        }
        for row in self.ticked() {
            if let Err(reason) = row.when.schedule(cx) {
                let name = model::capitalized(&self.called(row, cx));
                return Availability::unavailable(format!("{name}: {reason}"));
            }
        }
        Availability::Available
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow(window, cx);
        if !self.gate(cx).is_available() {
            return;
        }
        let target = self.existing(cx);
        let into = match target {
            Some((id, _)) => ReuseInto::Existing(id),
            None => match self.details(cx) {
                Ok(details) => ReuseInto::New(details),
                Err(_) => return,
            },
        };
        let mut names = BTreeMap::new();
        let mut plans = Vec::new();
        for row in self.ticked() {
            let Ok(schedule) = row.when.schedule(cx) else {
                return;
            };
            names.insert(row.shown.id, self.called(row, cx));
            plans.push(MassPlanReuse {
                source: row.shown.id,
                shown: row.shown.revision,
                schedule,
                choir: NewValue::Keep,
                presider: NewValue::Keep,
                location: NewValue::Keep,
            });
        }
        let write = move |source| reuse(source, into, target, names, plans);
        let failed = format!("Couldn\u{2019}t reuse the plans of {}.", self.title);
        let done = move |index: &mut MassesIndex,
                         (celebration, new, made),
                         open,
                         window: &mut Window,
                         cx: &mut Context<MassesIndex>| {
            index.plans_copied(celebration, new, made, open, window, cx);
        };
        save(self, write, failed, done, window, cx);
    }

    fn render_form(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.follow(window, cx);
        let plans = self.render_plans(environment, cx);
        let into = self.render_into(environment, cx);
        let preview = self.render_preview(environment, cx);
        let title = self.title.clone();
        let times = self.rows.iter().map(|row| &row.when.time);
        let fields: Vec<&FieldState> = times.chain([&self.date, &self.name]).collect();
        column(fields, environment, cx)
            .debug_selector(|| "reuse-form".into())
            .child(plans)
            .child(into)
            .children(preview)
            .child(hint(
                format!(
                    "The copies are independent: later edits to either plan don\u{2019}t affect \
                     the other. {title} keeps its plans."
                ),
                environment,
            ))
            .children(failure(FAILED, &self.saving, environment))
            .into_any_element()
    }

    fn render_plans(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let surface = tokens::palette(environment.appearance()).surface;
        let library = self.library.read(cx).library();
        let records = self.saving.store.read(cx).records();
        let into = self.existing(cx).map(|(id, _)| id);
        // Read before the controls, which borrow the context to be built.
        let said: Vec<(String, String, Option<String>)> = self
            .rows
            .iter()
            .map(|row| {
                let plan = records.plans.plan(row.shown.id).ok();
                let label = plan.map_or_else(String::new, |plan| {
                    let choir = plan.details().choir;
                    let choir = choir.and_then(|id| library.choirs().find(|each| each.id() == id));
                    copy::plan_label(plan, choir.map(|choir| choir.name()))
                });
                let time = CivilTime::from_typed(&row.when.time.value(cx)).ok();
                let at = into.zip(row.when.date(cx)).zip(time);
                let same = at.filter(|_| row.ticked).and_then(|((into, date), time)| {
                    copy::same_time(records, library, into, date, time)
                });
                (label, self.called(row, cx), same)
            })
            .collect();
        let warning = tokens::palette(environment.appearance()).warning;
        let rows = self.rows.iter().zip(said).enumerate();
        let rows = rows.map(|(at, (row, (label, name, same)))| {
            let weak = cx.weak_entity();
            let state = if row.ticked { "chosen" } else { "not chosen" };
            let id = SharedString::from(format!("reuse-plan-{at}"));
            let toggle = Button::new(id, label.clone(), environment)
                .name(format!("Copy {label}, {name}, {state}"))
                .icon(icon::CHECK)
                .icon_hidden(!row.ticked)
                .on_surface(surface)
                .on_activate(move |_, cx| {
                    let _ = weak.update(cx, |form, cx| {
                        if let Some(row) = form.rows.get_mut(at) {
                            row.ticked = !row.ticked;
                        }
                        changed(form, cx);
                    });
                });
            let when = row.ticked.then(|| {
                let reach: Reach<Self> =
                    Rc::new(move |form: &mut Self| form.rows.get_mut(at).map(|row| &mut row.when));
                let id = format!("reuse-{at}");
                let label = format!("New time for {name}");
                let selector = format!("{id}-same-time");
                let same = same.map(|same| {
                    div()
                        .debug_selector(move || selector)
                        .text_color(rgb(warning))
                        .child(same)
                });
                group(environment)
                    .child(row.when.render_date(&id, reach, environment, cx))
                    .child(row.when.render_time(&id, label, environment, cx))
                    .children(same)
            });
            group(environment)
                .child(div().flex().child(toggle))
                // Tells two Masses at one hour apart.
                .child(hint(model::capitalized(&name), environment))
                .children(when)
        });
        let rows: Vec<_> = rows.collect();
        group(environment)
            .debug_selector(|| "reuse-plans".into())
            .child(hint("Mass plans to copy", environment))
            .children(rows)
            .into_any_element()
    }

    fn render_into(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let surface = tokens::palette(environment.appearance()).surface;
        let options = [EXISTING, NEW].map(|label| RadioOption {
            label: label.into(),
            description: None,
            badge: None,
        });
        let weak = cx.weak_entity();
        let into = RadioGroup::new(
            "reuse-into",
            "Into",
            options.into(),
            &self.into,
            environment,
        )
        .on_surface(surface)
        .on_select(move |_, _, cx| {
            let _ = weak.update(cx, changed);
        });
        let target = match self.making_new(cx) {
            false => {
                let weak = cx.weak_entity();
                let list = Select::new("reuse-target", "Celebration", &self.target, environment)
                    .on_surface(surface)
                    .on_select(move |_, _, cx| {
                        let _ = weak.update(cx, changed);
                    });
                div()
                    .debug_selector(|| "reuse-target".into())
                    .child(list)
                    .into_any_element()
            }
            true => {
                let weak = cx.weak_entity();
                let season = Select::new("reuse-season", "Season", &self.season, environment)
                    .on_surface(surface)
                    .on_select(move |_, _, cx| {
                        let _ = weak.update(cx, changed);
                    });
                let today = Some(self.today);
                let [date, title] =
                    date_and_title("reuse", &self.date, &self.name, today, environment, cx);
                group(environment)
                    .child(date)
                    .child(title)
                    .child(season)
                    .into_any_element()
            }
        };
        group(environment)
            .debug_selector(|| "reuse-into".into())
            .child(hint("Into", environment))
            .child(into)
            .child(target)
            .into_any_element()
    }

    /// What each copy would keep, leave to finish and leave behind.
    fn render_preview(
        &mut self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let records = self.saving.store.read(cx).records();
        let details = match self.making_new(cx) {
            true => Some(self.details(cx).ok()?),
            false => None,
        };
        let target = self.existing(cx);
        let plans = self.ticked().map(|row| {
            let now = records.plans.plan(row.shown.id);
            let now = now.map_or(row.shown.revision, |plan| plan.revision());
            (row.shown.id, now)
        });
        let key = Previewed {
            plans: plans.collect(),
            target,
            new: details
                .as_ref()
                .map(|details| (details.date, details.season)),
        };
        if self.preview.as_ref().is_none_or(|(last, _)| *last != key) {
            let into = match (&details, key.target) {
                (Some(details), _) => ReuseTarget::New {
                    id: CelebrationId::from_entity(fresh_entity()),
                    revision: RevisionId::from_entity(fresh_entity()),
                    details: details.clone(),
                },
                (None, Some((id, _))) => ReuseTarget::Existing(id),
                (None, None) => return None,
            };
            let said = self.ticked().filter_map(|row| {
                let said = copy::preview_reuse(&records.plans, row.shown.id, into.clone())?;
                Some((row.shown.id, said))
            });
            self.preview = Some((key, said.collect()));
        }
        let (_, said) = self.preview.as_ref()?;
        let scale = environment.preferences().scale;
        let names = copy::listing(&self.saving.store, &self.library, self.today, cx);
        let blocks = said.iter().map(|(plan, said)| {
            group(environment)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(gpui::px(scale.apply(tokens::typography::META.size)))
                        .child(model::capitalized(&names.name(Key::Plan(*plan)))),
                )
                .child(summary::render(said, summary::BEFORE, environment))
        });
        Some(
            group(environment)
                .debug_selector(|| "reuse-kept".into())
                .children(blocks)
                .into_any_element(),
        )
    }
}

impl Fields for ReuseForm {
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
        self.submit(window, cx);
    }

    fn unsaved(&self) -> String {
        format!("The plans reused from {} aren\u{2019}t saved.", self.title)
    }

    /// Shows what is stored now, so that the next press is about that.
    fn refused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let records = self.saving.store.read(cx).records();
        if let Ok(found) = records.plans.celebration(self.source) {
            self.title.clone_from(&found.details().title);
        }
        let mut times = Vec::new();
        self.rows.retain_mut(|row| {
            let now = records.plans.plan(row.shown.id);
            let now = now.ok().filter(|plan| plan.celebration() == self.source);
            if let Some(now) = now {
                row.shown.revision = now.revision();
                times.push(SharedString::from(now.schedule().time.to_string()));
            }
            now.is_some()
        });
        for (id, revision) in &mut self.targets {
            if let Ok(found) = records.plans.celebration(*id) {
                *revision = found.revision();
            }
        }
        let targets = self.targets.iter();
        let targets: Vec<_> = targets.map(|(id, _)| target_label(records, *id)).collect();
        self.target.set_choices(targets, window, cx);
        for (row, time) in self.rows.iter_mut().zip(times) {
            // A new time the operator typed stays.
            if row.when.time.value(cx) == row.filled {
                row.when.time.set_value(time.clone(), window, cx);
                row.filled = time;
            }
        }
        cx.notify();
    }
}
