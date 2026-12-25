//! **Add Mass**: one more Mass of a Celebration, from a template or empty
//! (Decisions 74, 79, 85 and 288).

use std::rc::Rc;

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{CelebrationId, ChoirId, MassPlanId, MassTemplateId, RevisionId},
    mass_planning::{
        CelebrationContext, MassPlans, NewPlan, NewValue, ParishDefaults, RankReason, Ranking,
        Schedule,
    },
    song_library::languages,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, KeyDownEvent, ParentElement,
    SharedString, Styled, Subscription, Task, WeakEntity, Window, div, prelude::*, rgb,
};
use storage::{MadeInStep, MassPlanContent};
use ui::{
    assets::icon,
    environment::UiEnvironment,
    overlay::{Overlay, Toast},
    primitives::{
        Availability,
        button::Button,
        field::{Field, FieldEvent, FieldState},
        radio::{RadioGroup, RadioOption},
        selection::{Choice, Select, SelectionState},
    },
    tokens,
};

use super::{
    super::{
        MassesIndex, MassesSource, model,
        store::{MassesStore, PlanChoices, UNREADABLE, read, refusal, refused_plan},
    },
    Fields, Surface, column, failure, group, hint,
};
use crate::{
    masses::templates::cards,
    songs::{LibraryStore, store::fresh_entity},
};

const FAILED: &str = "Couldn\u{2019}t add the Mass";
const EMPTY_START: &str = "No template: start empty";
const TEMPLATES_UNREADABLE: &str = "The Mass templates couldn\u{2019}t be read.";
const ANTICIPATED: &str = "Anticipated Mass of this Celebration";
/// The language of a Celebration's first Mass.
const FIRST_LANGUAGE: &str = "Cebuano";

/// What stands in the form's controls. A template left to the recommendation
/// is not a choice of the operator's.
#[derive(PartialEq)]
struct Typed {
    on: Option<usize>,
    anticipated: bool,
    time: SharedString,
    presider: SharedString,
    location: SharedString,
    language: Option<usize>,
    choir: Option<usize>,
    hand: Option<Option<MassTemplateId>>,
}

pub(in crate::masses::index) struct AddMassForm {
    index: WeakEntity<MassesIndex>,
    store: Entity<MassesStore>,
    surface: Surface,
    celebration: CelebrationId,
    title: String,
    context: CelebrationContext,
    /// The Celebration's date, then the day before where the calendar has one.
    dates: Vec<CivilDate>,
    /// What each of them is called.
    days: Vec<SharedString>,
    on: SelectionState,
    anticipated: bool,
    time: FieldState,
    presider: FieldState,
    location: FieldState,
    language: SelectionState,
    /// The Choirs offered after **No choir**, in their order, with their names.
    choirs: Vec<(ChoirId, String)>,
    choir: SelectionState,
    template: SelectionState,
    /// The template chosen by hand; `Some(None)` is to start empty.
    hand: Option<Option<MassTemplateId>>,
    /// `None` while the templates are being read.
    choices: Option<Result<PlanChoices, SharedString>>,
    /// The controls as the form opened.
    opened: Typed,
    saving: bool,
    error: Option<SharedString>,
    _load: Task<()>,
    _subscriptions: [Subscription; 3],
}

/// Reads the records again, makes the plan by the domain's rules and writes it.
async fn add(
    source: Rc<dyn MassesSource>,
    celebration: CelebrationId,
    template: Option<MassTemplateId>,
    language: &'static str,
    new: NewPlan,
) -> Result<(MassPlanId, MadeInStep), SharedString> {
    let records = read(source.as_ref()).await.map_err(|_| UNREADABLE)?;
    let mut plans: MassPlans = records.plans;
    let defaults = ParishDefaults::default();
    let made = match template {
        Some(template) => {
            let choices = source.choices().await;
            let choices = choices.map_err(|_| TEMPLATES_UNREADABLE)?;
            let template = choices.templates.template(template);
            let template =
                template.map_err(|_| "That template is no longer there. Choose another.")?;
            plans.create_from_template(
                celebration,
                new,
                template,
                &defaults,
                &choices.latest,
                fresh_entity,
            )
        }
        None => plans.create_empty(celebration, new, language, &defaults, fresh_entity),
    };
    let content = MassPlanContent::from(made.map_err(refused_plan)?);
    let added = source.add_plan(celebration, content).await;
    let (record, made) = added.map_err(refusal)?;
    Ok((record.plan.id(), made))
}

/// Why the template on show is there, in words.
fn reason(ranking: &Ranking, chosen: Option<MassTemplateId>, language: &str) -> String {
    let recommended = ranking.preselected;
    if ranking.entries.is_empty() {
        return format!("No {language} template yet. The plan starts empty.");
    }
    let Some(chosen) = chosen else {
        let none = match recommended {
            Some(_) => "",
            None => " No template is made for this day.",
        };
        return format!("An empty plan with the usual sections and no items.{none}");
    };
    if recommended != Some(chosen) {
        return match recommended {
            Some(_) => "Chosen instead of the recommendation.".to_owned(),
            None => "No template is made for this day, so none is recommended.".to_owned(),
        };
    }
    let entry = ranking
        .entries
        .iter()
        .find(|entry| entry.template == chosen);
    match entry.map(|entry| entry.reason) {
        Some(RankReason::Applicable { day, season }) => {
            let day = day.map(cards::day_label);
            let season = season.map(cards::season_label);
            let fits = match (day, season) {
                (Some(day), Some(season)) => format!("{day} in {season}"),
                (day, season) => day.or(season).unwrap_or_default().to_owned(),
            };
            format!("Recommended: made for {fits}.")
        }
        _ => format!("Recommended: the fallback template for {language}."),
    }
}

/// The trimmed text of `field`, or none.
fn text(field: &FieldState, cx: &App) -> Option<String> {
    let value = field.value(cx);
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

impl AddMassForm {
    /// Opens the slideover for `celebration`, if it can still be read.
    pub(in crate::masses::index) fn open(
        index: WeakEntity<MassesIndex>,
        store: Entity<MassesStore>,
        library: &Entity<LibraryStore>,
        surface: Surface,
        celebration: CelebrationId,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let records = store.read(cx).records();
        let found = records.plans.celebration(celebration).ok()?;
        let another = records.plans.plans_of(celebration).next().is_some();
        let date = found.details().date;
        let title = found.details().title.clone();
        let described = format!("{title} \u{b7} {}", model::day(date, true));
        let kept = surface.clone();
        let form = cx.new(|cx| Self::new(index, store, library, kept, celebration, window, cx));
        let body = form.clone();
        let (gate, submit) = (form.clone(), form.clone());
        let heading = match another {
            true => "Add another Mass",
            false => "Add a Mass",
        };
        let overlay = Overlay::slideover(heading)
            .description(described)
            .body(move |environment, window, cx| {
                body.update(cx, |form, cx| form.render_form(environment, window, cx))
            })
            .primary_gated(
                "Create Mass plan",
                move |cx| gate.read(cx).gate(cx),
                move |window, cx| {
                    submit.update(cx, |form, cx| form.submit(window, cx));
                },
            )
            .secondary("Cancel", |_, _| {});
        surface.open(overlay, &form, window, cx);
        let time = form.read(cx).time.clone();
        time.focus(window, cx);
        Some(form)
    }

    fn new(
        index: WeakEntity<MassesIndex>,
        store: Entity<MassesStore>,
        library: &Entity<LibraryStore>,
        surface: Surface,
        celebration: CelebrationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let records = store.read(cx).records();
        let found = records.plans.celebration(celebration).ok();
        let context = found.map(|found| found.context()).unwrap_or_default();
        let title = found.map_or_else(String::new, |found| found.details().title.clone());
        let date = found.map(|found| found.details().date);
        let dates: Vec<CivilDate> = date
            .into_iter()
            .chain(date.and_then(CivilDate::previous))
            .collect();
        let sibling = records.plans.plans_of(celebration).next();
        let spoken = sibling.map_or(FIRST_LANGUAGE, |plan| plan.language());
        let spoken = languages().iter().position(|each| each.name() == spoken);
        let days = dates.iter().enumerate().map(|(at, date)| {
            let day = model::day(*date, true);
            match at {
                0 => SharedString::from(day),
                _ => format!("{day}, the evening before").into(),
            }
        });
        let days: Vec<SharedString> = days.collect();
        let on = days.iter().cloned().map(Choice::new);
        let on = SelectionState::new(on.collect(), Some(0), cx);
        let language = languages().iter().map(|each| Choice::new(each.name()));
        let language = SelectionState::new(language.collect(), spoken, cx);
        let mut choirs = Vec::new();
        let mut named = vec![Choice::new(model::NO_CHOIR)];
        for choir in library.read(cx).library().choirs() {
            if !choir.is_archived() {
                choirs.push((choir.id(), choir.name().to_owned()));
                named.push(Choice::new(choir.name().to_owned()));
            }
        }
        let choir = SelectionState::new(named, Some(0), cx);
        let template = SelectionState::new(vec![Choice::new(EMPTY_START)], Some(0), cx);
        let time = FieldState::new(window, cx);
        let presider = FieldState::new(window, cx);
        let location = FieldState::new(window, cx);
        let subscriptions = [&time, &presider, &location].map(|field| {
            let weak = cx.weak_entity();
            field.subscribe(cx, move |event, cx| {
                if event == FieldEvent::Changed {
                    let _ = weak.update(cx, |form, cx| form.changed(cx));
                }
            })
        });
        let load = store.update(cx, |store, cx| store.choices(cx));
        let load = cx.spawn(async move |this, cx| {
            let choices = load.await;
            let _ = this.update(cx, |this, cx| {
                this.choices = Some(choices);
                cx.notify();
            });
        });
        let mut form = Self {
            index,
            store,
            surface,
            celebration,
            title,
            context,
            dates,
            days,
            on,
            anticipated: false,
            time,
            presider,
            location,
            language,
            choirs,
            choir,
            template,
            hand: None,
            choices: None,
            opened: Typed {
                on: None,
                anticipated: false,
                time: SharedString::default(),
                presider: SharedString::default(),
                location: SharedString::default(),
                language: None,
                choir: None,
                hand: None,
            },
            saving: false,
            error: None,
            _load: load,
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
            on: self.on.selected(cx),
            anticipated: self.anticipated,
            time: self.time.value(cx),
            presider: self.presider.value(cx),
            location: self.location.value(cx),
            language: self.language.selected(cx),
            choir: self.choir.selected(cx),
            hand: self.hand,
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        cx.notify();
    }

    fn spoken(&self, cx: &App) -> &'static str {
        let at = self.language.selected(cx);
        let language = at.and_then(|at| languages().get(at));
        language.map_or(FIRST_LANGUAGE, |language| language.name())
    }

    /// The templates of the language on show, best first.
    fn ranking(&self, cx: &App) -> Ranking {
        match &self.choices {
            Some(Ok(choices)) => choices.templates.rank(self.spoken(cx), self.context),
            _ => Ranking {
                entries: Vec::new(),
                preselected: None,
            },
        }
    }

    /// The template on show: the one chosen by hand while it is still offered,
    /// else the recommendation.
    fn chosen(&self, ranking: &Ranking) -> Option<MassTemplateId> {
        match self.hand {
            Some(None) => None,
            Some(Some(id)) if ranking.entries.iter().any(|entry| entry.template == id) => Some(id),
            _ => ranking.preselected,
        }
    }

    fn evening_before(&self, cx: &App) -> bool {
        self.on.selected(cx) == Some(1)
    }

    /// When the Mass would be held, or what is still to say.
    fn schedule(&self, cx: &App) -> Result<Schedule, &'static str> {
        let time = self.time.value(cx);
        if time.trim().is_empty() {
            return Err("Type the time first");
        }
        let time = CivilTime::from_typed(&time).map_err(|_| "Type a time like 6:00 PM or 18:00")?;
        let evening = self.evening_before(cx);
        if evening && !self.anticipated {
            return Err("Confirm Anticipated for the evening before");
        }
        let date = self.dates.get(usize::from(evening));
        let date = *date.ok_or("The Celebration can\u{2019}t be read")?;
        Ok(Schedule {
            date,
            time,
            anticipated: evening,
        })
    }

    fn gate(&self, cx: &App) -> Availability {
        if self.saving {
            return Availability::Disabled;
        }
        if self.choices.is_none() {
            return Availability::unavailable("Reading the templates\u{2026}");
        }
        match self.schedule(cx) {
            Ok(_) => Availability::Available,
            Err(reason) => Availability::unavailable(reason),
        }
    }

    /// The other Mass at the same date and time, told in words.
    fn same_time(&self, cx: &App) -> Option<String> {
        let evening = self.evening_before(cx);
        let date = *self.dates.get(usize::from(evening))?;
        let time = CivilTime::from_typed(&self.time.value(cx)).ok()?;
        let records = self.store.read(cx).records();
        let other = records.plans.plans_of(self.celebration).find(|plan| {
            let schedule = plan.schedule();
            !plan.archive_state().is_archived() && schedule.date == date && schedule.time == time
        })?;
        let named = other.details().choir;
        let named = named.and_then(|id| self.choirs.iter().find(|(choir, _)| *choir == id));
        let choir = named.map_or(model::NO_CHOIR, |(_, name)| name);
        let presider = other.details().presider.as_deref();
        let presider = presider.map_or_else(String::new, |name| format!(", {name}"));
        Some(format!(
            "There is already a {time} Mass on {}: {}, {choir}{presider}. You can still add this one.",
            model::day(date, true),
            other.language(),
        ))
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.choices.is_none() {
            return;
        }
        let Ok(schedule) = self.schedule(cx) else {
            return;
        };
        self.saving = true;
        self.error = None;
        let template = self.chosen(&self.ranking(cx));
        let language = self.spoken(cx);
        let choir = self.choir.selected(cx).and_then(|at| at.checked_sub(1));
        let choir = choir.and_then(|at| self.choirs.get(at).map(|(id, _)| *id));
        let new = NewPlan {
            id: MassPlanId::from_entity(fresh_entity()),
            revision: RevisionId::from_entity(fresh_entity()),
            schedule,
            choir: NewValue::Set(choir),
            presider: NewValue::Set(text(&self.presider, cx)),
            location: NewValue::Set(text(&self.location, cx)),
        };
        let celebration = self.celebration;
        let task = self.store.update(cx, |store, cx| {
            store.submit(
                move |source| add(source, celebration, template, language, new),
                cx,
            )
        });
        // Held, so a save that outlives the slideover is still reported.
        let form = cx.entity();
        window
            .spawn(cx, async move |cx| {
                let outcome = task.await;
                let _ = cx.update(|window, cx| {
                    form.update(cx, |form, cx| form.settle(outcome, window, cx));
                });
            })
            .detach();
        cx.notify();
    }

    fn settle(
        &mut self,
        outcome: Result<(MassPlanId, MadeInStep), SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        let open = self.surface.is_open();
        let celebration = self.celebration;
        match outcome {
            Ok((plan, made)) => {
                self.surface.close(window, cx);
                let _ = self.index.update(cx, |index, cx| {
                    index.plan_added(celebration, plan, made, open, window, cx);
                });
            }
            Err(reason) if open => self.error = Some(reason),
            Err(reason) => {
                let failed = format!("Couldn\u{2019}t add the Mass of {}. {reason}", self.title);
                self.surface.host.notify(Toast::failure(failed), cx);
            }
        }
        cx.notify();
    }

    fn render_form(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let surface = palette.surface;
        let time = self.time.value(cx);
        let time_hint = match CivilTime::from_typed(&time) {
            Ok(time) => format!("Will be stored as {time}."),
            Err(_) => "Such as 6, 6:00 PM or 18:00.".to_owned(),
        };
        let warning = self.same_time(cx).map(|said| {
            div()
                .debug_selector(|| "add-mass-same-time".into())
                .text_color(rgb(palette.warning))
                .child(said)
        });
        let language = {
            let weak = cx.weak_entity();
            let list = Select::new("add-mass-language", "Language", &self.language, environment)
                .on_surface(surface)
                .on_select(move |_, _, cx| {
                    let _ = weak.update(cx, |form, cx| form.changed(cx));
                });
            div()
                .debug_selector(|| "add-mass-language".into())
                .child(list)
        };
        let choir = {
            let weak = cx.weak_entity();
            let list = Select::new("add-mass-choir", "Choir", &self.choir, environment)
                .on_surface(surface)
                .on_select(move |_, _, cx| {
                    let _ = weak.update(cx, |form, cx| form.changed(cx));
                });
            div().debug_selector(|| "add-mass-choir".into()).child(list)
        };
        let field = |id: &'static str, name: &'static str, state: &FieldState| {
            let field = Field::new(id, name, state, environment).on_surface(surface);
            div()
                .debug_selector(move || id.into())
                .child(field.placeholder("Optional"))
        };
        // **Start from** goes first, with Duplicate and Reuse (T3.7d).
        column(environment)
            .debug_selector(|| "add-mass-form".into())
            .on_key_down(cx.listener(|form, event: &KeyDownEvent, window, cx| {
                // Enter in a field does what **Create Mass plan** does.
                let typing = [&form.time, &form.presider, &form.location]
                    .iter()
                    .any(|field| field.focus_handle(cx).is_focused(window));
                let enter = event.keystroke.key == "enter" && !event.keystroke.modifiers.modified();
                if enter && typing {
                    form.submit(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.render_date(environment, cx))
            .child(
                group(environment)
                    .debug_selector(|| "add-mass-time".into())
                    .child(
                        Field::new("add-mass-time-field", "Time", &self.time, environment)
                            .placeholder("18:00")
                            .on_surface(surface),
                    )
                    .child(hint(time_hint, environment))
                    .children(warning),
            )
            .child(language)
            .child(choir)
            .child(field("add-mass-presider", "Presider", &self.presider))
            .child(field("add-mass-location", "Location", &self.location))
            .child(self.render_template(environment, window, cx))
            .children(failure(FAILED, self.error.clone(), environment))
            .into_any_element()
    }

    /// The date, and the confirmation the evening before needs.
    fn render_date(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let surface = tokens::palette(environment.appearance()).surface;
        let options = self.days.iter().map(|label| RadioOption {
            label: label.clone(),
            description: None,
            badge: None,
        });
        let weak = cx.weak_entity();
        let dates = RadioGroup::new(
            "add-mass-date",
            "Date",
            options.collect(),
            &self.on,
            environment,
        )
        .on_surface(surface)
        .on_select(move |_, _, cx| {
            let _ = weak.update(cx, |form, cx| form.changed(cx));
        });
        let confirm = self.evening_before(cx).then(|| {
            let weak = cx.weak_entity();
            let (name, said) = match self.anticipated {
                true => (
                    "confirmed",
                    "Shows as Anticipated and uses this Celebration\u{2019}s readings.",
                ),
                false => (
                    "not confirmed",
                    "Ordo doesn\u{2019}t decide this from the time. Confirm it to plan the evening \
                     before.",
                ),
            };
            let toggle = Button::new("add-mass-anticipated", ANTICIPATED, environment)
                .name(format!("{ANTICIPATED}, {name}"))
                .icon(icon::CHECK)
                .icon_hidden(!self.anticipated)
                .on_surface(surface)
                .on_activate(move |_, cx| {
                    let _ = weak.update(cx, |form, cx| {
                        form.anticipated = !form.anticipated;
                        form.changed(cx);
                    });
                });
            group(environment)
                .child(div().flex().child(toggle))
                .child(hint(said, environment))
        });
        group(environment)
            .debug_selector(|| "add-mass-date".into())
            .child(hint("Date", environment))
            .child(dates)
            .children(confirm)
            .into_any_element()
    }

    /// The templates of the language, the recommendation marked and why the
    /// one on show is there.
    fn render_template(
        &self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let surface = tokens::palette(environment.appearance()).surface;
        let ranking = self.ranking(cx);
        let chosen = self.chosen(&ranking);
        let ids: Vec<MassTemplateId> = ranking.entries.iter().map(|entry| entry.template).collect();
        let said = match &self.choices {
            None => "Reading the templates\u{2026}".to_owned(),
            Some(Err(message)) => format!("{message} The plan can start empty."),
            Some(Ok(_)) => reason(&ranking, chosen, self.spoken(cx)),
        };
        let names = ids.iter().map(|id| {
            let choices = self.choices.as_ref().and_then(|read| read.as_ref().ok());
            let template = choices.and_then(|choices| choices.templates.template(*id).ok());
            let name = template.map_or_else(String::new, |template| template.name().to_owned());
            match ranking.preselected == Some(*id) {
                true => format!("{name} \u{b7} Recommended"),
                false => name,
            }
        });
        let names: Vec<Choice> = names
            .map(Choice::new)
            .chain([Choice::new(EMPTY_START)])
            .collect();
        self.template.set_choices(names, window, cx);
        let at = chosen.and_then(|chosen| ids.iter().position(|id| *id == chosen));
        let at = at.unwrap_or(ids.len());
        if self.template.selected(cx) != Some(at) {
            self.template.select(at, cx);
        }
        let weak = cx.weak_entity();
        let list = Select::new("add-mass-template", "Template", &self.template, environment)
            .on_surface(surface)
            .on_select(move |at, _, cx| {
                let _ = weak.update(cx, |form, cx| {
                    form.hand = at.map(|at| ids.get(at).copied());
                    form.changed(cx);
                });
            });
        group(environment)
            .debug_selector(|| "add-mass-template".into())
            .child(list)
            .child(hint(said, environment).debug_selector(|| "add-mass-template-reason".into()))
            .into_any_element()
    }
}

impl Fields for AddMassForm {
    fn typed(&self, cx: &App) -> bool {
        self.controls(cx) != self.opened
    }

    fn saving(&self) -> bool {
        self.saving
    }

    fn unsaved(&self) -> String {
        format!("The new Mass of {} isn\u{2019}t saved.", self.title)
    }
}
