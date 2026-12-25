//! **Add Mass**: one more Mass of a Celebration, from a template or empty
//! (Decisions 74, 79, 85 and 288).

use std::{collections::BTreeSet, rc::Rc};

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{CelebrationId, ChoirId, MassPlanId, MassTemplateId, RevisionId},
    mass_planning::{
        CelebrationContext, MassPlan, MassPlans, NewPlan, NewValue, ParishDefaults, RankReason,
        Ranking, ReuseTarget,
    },
    song_library::languages,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement, SharedString,
    Styled, Subscription, Task, WeakEntity, Window, div, prelude::*, rgb,
};
use storage::{MadeInStep, MassPlanContent, MassPlanReuse, ReuseInto};
use ui::{
    environment::UiEnvironment,
    overlay::Overlay,
    primitives::{
        Availability,
        field::{Field, FieldState},
        radio::{RadioGroup, RadioOption},
        selection::{Choice, Select, SelectionState},
    },
    tokens,
};

use super::{
    super::{
        MassesIndex, MassesSource,
        model::{self, Key},
        store::{MassesStore, PlanChoices, UNREADABLE, read, refusal, refused_plan},
    },
    Fields, Saving, Surface, changed, column,
    copy::{self, Job, SOURCES, Shown, Way},
    failure, group, hint, reuse, save,
    summary::{self, Summary},
    watch,
    when::{Reach, When},
};
use crate::{
    masses::templates::cards,
    songs::{LibraryStore, store::fresh_entity},
};

const FAILED: &str = "Couldn\u{2019}t add the Mass";
const EMPTY_START: &str = "No template: start empty";
/// The language of a Celebration's first Mass.
const FIRST_LANGUAGE: &str = "Cebuano";

/// How the new plan is begun.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::masses::index) enum Start {
    Template,
    Reuse,
    Duplicate,
}

impl Start {
    fn label(self) -> &'static str {
        match self {
            Self::Template => "From a template",
            Self::Reuse => "Reuse an earlier plan",
            Self::Duplicate => "Duplicate a Mass here",
        }
    }

    fn action(self) -> &'static str {
        match self {
            Self::Template => "Create Mass plan",
            Self::Reuse => "Reuse plan",
            Self::Duplicate => "Duplicate Mass",
        }
    }
}

/// What stands in the form's controls. A template left to the recommendation
/// is not a choice of the operator's.
#[derive(Default, PartialEq)]
struct Typed {
    start: Option<usize>,
    from: Option<MassPlanId>,
    search: SharedString,
    on: Option<usize>,
    anticipated: bool,
    time: SharedString,
    presider: SharedString,
    location: SharedString,
    language: Option<usize>,
    choir: Option<usize>,
    hand: Option<Option<MassTemplateId>>,
}

/// The controls a chosen plan fills.
#[derive(Clone, Default)]
struct Filled {
    presider: SharedString,
    location: SharedString,
    language: Option<usize>,
    choir: Option<usize>,
}

/// What a preview was worked out from.
#[derive(Clone, PartialEq)]
struct Previewed {
    start: Start,
    from: MassPlanId,
    revision: RevisionId,
    celebration: RevisionId,
    language: &'static str,
    template: Option<MassTemplateId>,
}

pub(in crate::masses::index) struct AddMassForm {
    saving: Saving,
    library: Entity<LibraryStore>,
    today: CivilDate,
    celebration: CelebrationId,
    /// Its revision as the form shows it.
    shown: RevisionId,
    title: String,
    context: CelebrationContext,
    starts: Vec<Start>,
    start: SelectionState,
    search: FieldState,
    /// The plan chosen to duplicate or reuse.
    from: Option<Shown>,
    sources: SelectionState,
    /// The search text, and the plan listed beside what it finds.
    pin: Option<(SharedString, Option<MassPlanId>)>,
    /// What the controls held before any plan was chosen.
    unfilled: Filled,
    /// What a chosen plan last put in them; a control that differs was typed.
    put: Filled,
    /// What they held before the first plan chosen, to go back to.
    before: Option<Filled>,
    when: When,
    presider: FieldState,
    location: FieldState,
    language: SelectionState,
    /// The Choirs offered after **No choir**, in their order.
    choirs: Vec<ChoirId>,
    choir_names: Vec<String>,
    choir: SelectionState,
    template: SelectionState,
    /// The template chosen by hand; `Some(None)` is to start empty.
    hand: Option<Option<MassTemplateId>>,
    /// `None` while the templates are being read.
    choices: Option<Result<PlanChoices, SharedString>>,
    preview: Option<(Previewed, Option<Summary>)>,
    /// The Parish defaults couldn't be read when the form opened.
    defaults_unread: bool,
    /// The controls as the form opened.
    opened: Typed,
    _load: Task<()>,
    _subscriptions: [Subscription; 4],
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
    // Empty: the form sets Presider and location, filled in or not.
    let defaults = ParishDefaults::default();
    let made = match template {
        Some(template) => {
            let choices = copy::choices(source.as_ref()).await?;
            let template = copy::template_of(&choices, template)?;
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
    /// Opens the slideover for `celebration`, if it can still be read,
    /// duplicating `duplicated` when given.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::masses::index) fn open(
        index: WeakEntity<MassesIndex>,
        store: Entity<MassesStore>,
        library: &Entity<LibraryStore>,
        surface: Surface,
        celebration: CelebrationId,
        duplicated: Option<MassPlanId>,
        today: CivilDate,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let records = store.read(cx).records();
        let found = records.plans.celebration(celebration).ok()?;
        let another = records.plans.plans_of(celebration).next().is_some();
        let date = found.details().date;
        let title = found.details().title.clone();
        let described = format!("{title} \u{b7} {}", model::day(date, true));
        let saving = Saving::new(index, store, surface.clone());
        let form = cx.new(|cx| Self::new(saving, library, celebration, today, window, cx));
        if let Some(plan) = duplicated {
            form.update(cx, |form, cx| {
                form.begin(Start::Duplicate, window, cx);
                form.pick(plan, window, cx);
                form.opened = form.controls(cx);
            });
        }
        let body = form.clone();
        let (gate, submit, named) = (form.clone(), form.clone(), form.clone());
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
                Start::Template.action(),
                move |cx| gate.read(cx).gate(cx),
                move |window, cx| {
                    submit.update(cx, |form, cx| form.submit(window, cx));
                },
            )
            .primary_named(move |cx| named.read(cx).way(cx).action().into());
        surface.open(overlay, &form, window, cx);
        let time = form.read(cx).when.time.clone();
        time.focus(window, cx);
        Some(form)
    }

    fn new(
        saving: Saving,
        library: &Entity<LibraryStore>,
        celebration: CelebrationId,
        today: CivilDate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let records = saving.store.read(cx).records();
        let found = records.plans.celebration(celebration).ok();
        let shown = found.map(|found| found.revision());
        let shown = shown.unwrap_or_else(|| RevisionId::from_entity(fresh_entity()));
        let context = found.map(|found| found.context()).unwrap_or_default();
        let title = found.map_or_else(String::new, |found| found.details().title.clone());
        let date = found.map(|found| found.details().date);
        let active = records.plans.plans_of(celebration);
        let active = active.filter(|plan| !plan.archive_state().is_archived());
        let earliest = active.min_by_key(|plan| (plan.schedule().date, plan.schedule().time));
        let spoken = earliest.map_or(FIRST_LANGUAGE, |plan| plan.language());
        let spoken = languages().iter().position(|each| each.name() == spoken);
        let mut starts = vec![Start::Template, Start::Reuse];
        if copy::here(records, celebration).next().is_some() {
            starts.push(Start::Duplicate);
        }
        let named = starts.iter().map(|each| Choice::new(each.label()));
        let start = SelectionState::new(named.collect(), Some(0), cx);
        let language = languages().iter().map(|each| Choice::new(each.name()));
        let language = SelectionState::new(language.collect(), spoken, cx);
        let mut choirs = Vec::new();
        let mut choir_names = vec![model::NO_CHOIR.to_owned()];
        for choir in library.read(cx).library().choirs() {
            if !choir.is_archived() {
                choirs.push(choir.id());
                choir_names.push(choir.name().to_owned());
            }
        }
        let named = choir_names.iter().cloned().map(Choice::new);
        let choir = SelectionState::new(named.collect(), Some(0), cx);
        let template = SelectionState::new(vec![Choice::new(EMPTY_START)], Some(0), cx);
        let sources = SelectionState::new(Vec::new(), None, cx);
        let when = When::new(date, false, window, cx);
        let search = FieldState::new(window, cx);
        let presider = FieldState::new(window, cx);
        let location = FieldState::new(window, cx);
        // A Mass made from a template starts with these; copying a plan puts
        // its own over them.
        let records = saving.store.read(cx).records();
        let defaults_unread = records.defaults.is_none();
        let defaults = records.defaults.as_ref().map(|all| all.for_new_plans());
        let defaults = defaults.unwrap_or_default();
        if let Some(name) = defaults.presider {
            presider.set_value(name, window, cx);
        }
        if let Some(name) = defaults.location {
            location.set_value(name, window, cx);
        }
        let subscriptions = watch([&when.time, &search, &presider, &location], cx);
        let load = saving.store.update(cx, |store, cx| store.choices(cx));
        let load = cx.spawn(async move |this, cx| {
            let choices = load.await;
            let _ = this.update(cx, |this, cx| {
                this.choices = Some(choices);
                cx.notify();
            });
        });
        let mut form = Self {
            saving,
            library: library.clone(),
            today,
            celebration,
            shown,
            title,
            context,
            starts,
            start,
            search,
            from: None,
            sources,
            pin: None,
            unfilled: Filled::default(),
            put: Filled::default(),
            before: None,
            when,
            presider,
            location,
            language,
            choirs,
            choir_names,
            choir,
            template,
            hand: None,
            choices: None,
            preview: None,
            defaults_unread,
            opened: Typed::default(),
            _load: load,
            _subscriptions: subscriptions,
        };
        form.opened = form.controls(cx);
        form.unfilled = form.filled(cx);
        form.put = form.unfilled.clone();
        form
    }

    /// What the preview says, for a test.
    #[cfg(test)]
    pub(in crate::masses::index) fn kept(&self) -> Option<&Summary> {
        self.preview.as_ref().and_then(|(_, said)| said.as_ref())
    }

    /// The Presider and location the form holds, for a test.
    #[cfg(test)]
    pub(in crate::masses::index) fn names_shown(&self, cx: &App) -> (String, String) {
        let text = |field: &FieldState| field.value(cx).to_string();
        (text(&self.presider), text(&self.location))
    }

    /// Puts the keyboard in the Presider, for a test.
    #[cfg(test)]
    pub(in crate::masses::index) fn focus_presider(&self, window: &mut Window, cx: &mut App) {
        self.presider.focus(window, cx);
    }

    /// Puts the keyboard in the search for an earlier plan, for a test.
    #[cfg(test)]
    pub(in crate::masses::index) fn focus_search(&self, window: &mut Window, cx: &mut App) {
        self.search.focus(window, cx);
    }

    /// The same for the time.
    #[cfg(test)]
    pub(in crate::masses::index) fn focus_time(&self, window: &mut Window, cx: &mut App) {
        self.when.time.focus(window, cx);
    }

    fn controls(&self, cx: &App) -> Typed {
        Typed {
            start: self.start.selected(cx),
            from: self.from.map(|from| from.id),
            search: self.search.value(cx),
            on: self.when.chosen_day(cx),
            anticipated: self.when.anticipated(),
            time: self.when.time.value(cx),
            presider: self.presider.value(cx),
            location: self.location.value(cx),
            language: self.language.selected(cx),
            choir: self.choir.selected(cx),
            hand: self.hand,
        }
    }

    /// How the plan is begun.
    fn way(&self, cx: &App) -> Start {
        let at = self.start.selected(cx);
        let way = at.and_then(|at| self.starts.get(at));
        way.copied().unwrap_or(Start::Template)
    }

    fn filled(&self, cx: &App) -> Filled {
        Filled {
            presider: self.presider.value(cx),
            location: self.location.value(cx),
            language: self.language.selected(cx),
            choir: self.choir.selected(cx),
        }
    }

    /// Takes another way in, which drops the plan chosen for the last one and
    /// what it filled in.
    fn begin(&mut self, way: Start, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(before) = self.before.take() {
            let now = self.filled(cx);
            if now.presider == self.put.presider {
                self.presider.set_value(before.presider, window, cx);
            }
            if now.location == self.put.location {
                self.location.set_value(before.location, window, cx);
            }
            if now.language == self.put.language
                && let Some(at) = before.language
            {
                self.language.select(at, cx);
            }
            if now.choir == self.put.choir
                && let Some(at) = before.choir
            {
                self.choir.select(at, cx);
            }
            self.put = self.unfilled.clone();
        }
        self.pin = None;
        if let Some(at) = self.starts.iter().position(|each| *each == way) {
            self.start.select(at, cx);
        }
        self.from = None;
        self.hand = None;
        self.sources = SelectionState::new(Vec::new(), None, cx);
    }

    /// Chooses the plan to copy and shows what it holds in the controls.
    fn pick(&mut self, plan: MassPlanId, window: &mut Window, cx: &mut Context<Self>) {
        self.fill(plan, window, cx);
        changed(self, cx);
    }

    /// The same, leaving a refusal on show. What the operator typed stays.
    fn fill(&mut self, plan: MassPlanId, window: &mut Window, cx: &mut Context<Self>) {
        let records = self.saving.store.read(cx).records();
        let Ok(found) = records.plans.plan(plan) else {
            return;
        };
        let revision = found.revision();
        let language = found.language();
        let details = found.details();
        let (choir, presider, location) = (
            details.choir,
            details.presider.clone(),
            details.location.clone(),
        );
        self.from = Some(Shown { id: plan, revision });
        let now = self.filled(cx);
        self.before.get_or_insert_with(|| now.clone());
        // A reused plan keeps its language, whatever was chosen.
        let keeps = self.way(cx) == Start::Reuse || now.language == self.put.language;
        let at = languages().iter().position(|each| each.name() == language);
        if let Some(at) = at.filter(|_| keeps) {
            self.language.select(at, cx);
            self.put.language = Some(at);
        }
        if now.presider == self.put.presider {
            let value = SharedString::from(presider.unwrap_or_default());
            self.put.presider = value.clone();
            self.presider.set_value(value, window, cx);
        }
        if now.location == self.put.location {
            let value = SharedString::from(location.unwrap_or_default());
            self.put.location = value.clone();
            self.location.set_value(value, window, cx);
        }
        // A Choir that is archived by now is still the source's.
        if let Some(id) = choir
            && !self.choirs.contains(&id)
        {
            let library = self.library.read(cx).library();
            let found = library.choirs().find(|choir| choir.id() == id);
            let name = found.map_or("The same choir", |choir| choir.name());
            self.choirs.push(id);
            self.choir_names.push(format!("{name} \u{b7} Archived"));
            let named = self.choir_names.iter().cloned().map(Choice::new);
            self.choir.set_choices(named.collect(), window, cx);
        }
        if now.choir == self.put.choir {
            let at = choir.and_then(|id| self.choirs.iter().position(|each| *each == id));
            let at = at.map_or(0, |at| at + 1);
            self.choir.select(at, cx);
            self.put.choir = Some(at);
        }
    }

    fn spoken(&self, cx: &App) -> &'static str {
        let at = self.language.selected(cx);
        let language = at.and_then(|at| languages().get(at));
        language.map_or(FIRST_LANGUAGE, |language| language.name())
    }

    /// Whether the duplicate is into another language, which needs a template.
    fn deriving(&self, cx: &App) -> bool {
        let from = self.from.filter(|_| self.way(cx) == Start::Duplicate);
        let records = self.saving.store.read(cx).records();
        let source = from.and_then(|from| records.plans.plan(from.id).ok());
        source.is_some_and(|source| source.language() != self.spoken(cx))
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

    /// The name of the template on show, once the templates are read.
    #[cfg(test)]
    pub(in crate::masses::index) fn template_shown(&self, cx: &App) -> Option<String> {
        let choices = self.choices.as_ref()?.as_ref().ok()?;
        let chosen = self.chosen(&self.ranking(cx));
        let template = chosen.and_then(|id| choices.templates.template(id).ok());
        let name = template.map_or(EMPTY_START, |template| template.name());
        Some(name.to_owned())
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

    /// The template a duplicate into another language is built on, which is
    /// never none.
    fn derived_from(&self, ranking: &Ranking) -> Option<MassTemplateId> {
        let first = ranking.entries.first().map(|entry| entry.template);
        self.chosen(ranking).or(first)
    }

    fn gate(&self, cx: &App) -> Availability {
        if self.saving.busy {
            return Availability::Disabled;
        }
        let way = self.way(cx);
        match way {
            Start::Duplicate if self.from.is_none() => {
                return Availability::unavailable("Choose the Mass to duplicate first");
            }
            Start::Reuse if self.from.is_none() => {
                return Availability::unavailable("Choose the earlier plan first");
            }
            _ => {}
        }
        let deriving = self.deriving(cx);
        if way == Start::Template || deriving {
            match &self.choices {
                None => return Availability::unavailable("Reading the templates\u{2026}"),
                Some(Err(message)) if deriving => {
                    return Availability::unavailable(message.clone());
                }
                Some(_) if deriving && self.ranking(cx).entries.is_empty() => {
                    let language = self.spoken(cx);
                    return Availability::unavailable(format!(
                        "No {language} template to duplicate into"
                    ));
                }
                Some(_) => {}
            }
        }
        match self.when.schedule(cx) {
            Ok(_) => Availability::Available,
            Err(reason) => Availability::unavailable(reason),
        }
    }

    /// The other Mass at the same date and time, told in words.
    fn same_time(&self, cx: &App) -> Option<String> {
        let date = self.when.date(cx)?;
        let time = CivilTime::from_typed(&self.when.time.value(cx)).ok()?;
        let records = self.saving.store.read(cx).records();
        let library = self.library.read(cx).library();
        copy::same_time(records, library, self.celebration, date, time)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.gate(cx).is_available() {
            return;
        }
        let Ok(schedule) = self.when.schedule(cx) else {
            return;
        };
        let language = self.spoken(cx);
        let choir = self.choir.selected(cx).and_then(|at| at.checked_sub(1));
        let choir = choir.and_then(|at| self.choirs.get(at).copied());
        let new = NewPlan {
            id: MassPlanId::from_entity(fresh_entity()),
            revision: RevisionId::from_entity(fresh_entity()),
            schedule,
            choir: NewValue::Set(choir),
            presider: NewValue::Set(text(&self.presider, cx)),
            location: NewValue::Set(text(&self.location, cx)),
        };
        let celebration = self.celebration;
        let way = self.way(cx);
        let done = move |index: &mut MassesIndex,
                         (plan, made, said): (MassPlanId, MadeInStep, Option<Summary>),
                         open,
                         window: &mut Window,
                         cx: &mut Context<MassesIndex>| {
            match said {
                Some(said) => {
                    let new = vec![(plan, said)];
                    index.plans_copied(celebration, new, made, open, window, cx);
                }
                None => index.plan_added(celebration, plan, made, open, window, cx),
            }
        };
        let failed = format!("Couldn\u{2019}t add the Mass of {}.", self.title);
        let Some(from) = self.from.filter(|_| way != Start::Template) else {
            let template = self.chosen(&self.ranking(cx));
            let write = move |source| async move {
                let added = add(source, celebration, template, language, new).await;
                added.map(|(plan, made)| (plan, made, None))
            };
            save(self, write, failed, done, window, cx);
            return;
        };
        let names = copy::listing(&self.saving.store, &self.library, self.today, cx);
        let name = names.name(Key::Plan(from.id));
        let shown = self.shown;
        let way = match way {
            Start::Reuse => {
                let names = [(from.id, name)].into_iter().collect();
                let plans = vec![MassPlanReuse {
                    source: from.id,
                    shown: from.revision,
                    schedule: new.schedule,
                    choir: new.choir,
                    presider: new.presider,
                    location: new.location,
                }];
                let write = move |source| async move {
                    let into = ReuseInto::Existing(celebration);
                    let target = Some((celebration, shown));
                    let done = reuse::reuse(source, into, target, names, plans).await?;
                    let (_, new, made) = done;
                    let (plan, said) = new.into_iter().next().ok_or(UNREADABLE)?;
                    Ok::<_, SharedString>((plan, made, Some(said)))
                };
                save(self, write, failed, done, window, cx);
                return;
            }
            Start::Duplicate if self.deriving(cx) => {
                let ranking = self.ranking(cx);
                let Some(template) = self.derived_from(&ranking) else {
                    return;
                };
                Way::Derive {
                    template,
                    language,
                    sung: self.sung(language, cx),
                }
            }
            _ => Way::Duplicate,
        };
        let job = Job {
            way,
            from,
            name,
            celebration,
            celebration_shown: shown,
            new,
        };
        let write = move |source| async move {
            let made = copy::copy(source, job).await;
            made.map(|(plan, made, said)| (plan, made, Some(said)))
        };
        save(self, write, failed, done, window, cx);
    }

    /// The Arrangements that are sung in `language`.
    fn sung(&self, language: &str, cx: &App) -> BTreeSet<domain::identity::ArrangementId> {
        let library = self.library.read(cx).library();
        library
            .arrangements()
            .filter(|each| each.languages().iter().any(|name| name == language))
            .map(|each| each.id())
            .collect()
    }

    fn render_form(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let surface = palette.surface;
        let way = self.way(cx);
        let same = self.same_time(cx);
        let same = same.map(|said| {
            div()
                .debug_selector(|| "add-mass-same-time".into())
                .text_color(rgb(palette.warning))
                .child(said)
        });
        let reach: Reach<Self> = Rc::new(|form: &mut Self| Some(&mut form.when));
        let date = self.when.render_date("add-mass", reach, environment, cx);
        let time = self
            .when
            .render_time("add-mass", "Time", environment, cx)
            .children(same);
        // A reused plan keeps its language.
        let language = match way == Start::Reuse {
            true => {
                let said = match self.from {
                    Some(_) => format!("Language: {}, as in the plan.", self.spoken(cx)),
                    None => "The language is the plan\u{2019}s.".to_owned(),
                };
                hint(said, environment).into_any_element()
            }
            false => {
                let weak = cx.weak_entity();
                let list =
                    Select::new("add-mass-language", "Language", &self.language, environment)
                        .on_surface(surface)
                        .on_select(move |_, _, cx| {
                            let _ = weak.update(cx, changed);
                        });
                div()
                    .debug_selector(|| "add-mass-language".into())
                    .child(list)
                    .into_any_element()
            }
        };
        let choir = {
            let weak = cx.weak_entity();
            let list = Select::new("add-mass-choir", "Choir", &self.choir, environment)
                .on_surface(surface)
                .on_select(move |_, _, cx| {
                    let _ = weak.update(cx, changed);
                });
            div().debug_selector(|| "add-mass-choir".into()).child(list)
        };
        let field = |id: &'static str, name: &'static str, state: &FieldState| {
            let field = Field::new(id, name, state, environment).on_surface(surface);
            div()
                .debug_selector(move || id.into())
                .child(field.placeholder("Optional"))
        };
        let unread = (self.defaults_unread && way == Start::Template).then(|| {
            let said = "The parish defaults couldn\u{2019}t be read, so none is filled in.";
            hint(said, environment).debug_selector(|| "add-mass-no-defaults".into())
        });
        let presider = field("add-mass-presider", "Presider", &self.presider);
        let location = field("add-mass-location", "Location", &self.location);
        let start = self.render_start(environment, cx);
        let sources =
            (way != Start::Template).then(|| self.render_sources(environment, window, cx));
        let templates = (way == Start::Template || self.deriving(cx))
            .then(|| self.render_template(environment, window, cx));
        let kept = self.render_preview(environment, cx);
        // Enter in the search must not save a Mass.
        column(
            [&self.when.time, &self.presider, &self.location],
            environment,
            cx,
        )
        .debug_selector(|| "add-mass-form".into())
        .child(start)
        .children(sources)
        .child(date)
        .child(time)
        .child(language)
        .child(choir)
        .children(unread)
        .child(presider)
        .child(location)
        .children(templates)
        .children(kept)
        .children(failure(FAILED, &self.saving, environment))
        .into_any_element()
    }

    fn render_start(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> AnyElement {
        let surface = tokens::palette(environment.appearance()).surface;
        let options = self.starts.iter().map(|each| RadioOption {
            label: each.label().into(),
            description: None,
            badge: None,
        });
        let weak = cx.weak_entity();
        let starts = self.starts.clone();
        let list = RadioGroup::new(
            "add-mass-start",
            "Start from",
            options.collect(),
            &self.start,
            environment,
        )
        .on_surface(surface)
        .on_select(move |at, window, cx| {
            let way = starts.get(at).copied();
            let _ = weak.update(cx, |form, cx| {
                if let Some(way) = way {
                    form.begin(way, window, cx);
                }
                changed(form, cx);
            });
        });
        group(environment)
            .debug_selector(|| "add-mass-start".into())
            .child(hint("Start from", environment))
            .child(list)
            .into_any_element()
    }

    /// The plans that can be copied, the chosen one among them.
    fn render_sources(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let surface = tokens::palette(environment.appearance()).surface;
        let way = self.way(cx);
        let query = self.search.value(cx);
        let names = copy::listing(&self.saving.store, &self.library, self.today, cx);
        let library = self.library.read(cx).library();
        let records = self.saving.store.read(cx).records();
        let found: Vec<&MassPlan> = match way {
            Start::Reuse => copy::earlier(records, self.celebration, &query),
            _ => copy::here(records, self.celebration).collect(),
        };
        let more = way == Start::Reuse && found.len() > SOURCES;
        let shown = if way == Start::Reuse {
            SOURCES
        } else {
            found.len()
        };
        let mut plans: Vec<&MassPlan> = found.into_iter().take(shown).collect();
        // The chosen one stays in view whatever is searched for, and stays
        // there until the search changes, so the list does not move under the
        // keyboard.
        if self.pin.as_ref().is_none_or(|(last, _)| *last != query) {
            let from = self.from.map(|from| from.id);
            let out = from.filter(|from| !plans.iter().any(|plan| plan.id() == *from));
            self.pin = Some((query, out));
        }
        let pinned = self.pin.as_ref().and_then(|(_, pinned)| *pinned);
        if let Some(plan) = pinned.and_then(|id| records.plans.plan(id).ok())
            && !plans.iter().any(|each| each.id() == plan.id())
        {
            plans.insert(0, plan);
        }
        let ids: Vec<MassPlanId> = plans.iter().map(|plan| plan.id()).collect();
        let at = self
            .from
            .and_then(|from| ids.iter().position(|id| *id == from.id));
        let options: Vec<RadioOption> = plans
            .into_iter()
            .map(|plan| {
                let choir = plan.details().choir;
                let choir = choir.and_then(|id| library.choirs().find(|each| each.id() == id));
                let label = copy::plan_label(plan, choir.map(|choir| choir.name()));
                // Tells two Masses at one hour apart.
                let name = model::capitalized(&names.name(Key::Plan(plan.id())));
                let archived = way == Start::Reuse && copy::archived(records, plan);
                RadioOption {
                    label: label.into(),
                    description: Some(name.into()),
                    badge: archived.then(|| "Archived".into()),
                }
            })
            .collect();
        let choices = options.iter().map(|each| Choice::new(each.label.clone()));
        self.sources.set_choices(choices.collect(), window, cx);
        if let Some(at) = at
            && self.sources.selected(cx) != Some(at)
        {
            self.sources.select(at, cx);
        }
        let (name, none) = match way {
            Start::Reuse => ("Earlier Mass plan", "No earlier Mass plan was found."),
            _ => (
                "Mass to duplicate",
                "This Celebration has no Mass to duplicate.",
            ),
        };
        let empty = options.is_empty();
        let weak = cx.weak_entity();
        let list = RadioGroup::new("add-mass-source", name, options, &self.sources, environment)
            .on_surface(surface)
            .on_select(move |at, window, cx| {
                let plan = ids.get(at).copied();
                let _ = weak.update(cx, |form, cx| {
                    if let Some(plan) = plan {
                        form.pick(plan, window, cx);
                    }
                });
            });
        let search = (way == Start::Reuse).then(|| {
            div().debug_selector(|| "add-mass-search".into()).child(
                Field::new(
                    "add-mass-search-field",
                    "Find by title or date",
                    &self.search,
                    environment,
                )
                .placeholder("All Souls, or Nov 2026")
                .on_surface(surface),
            )
        });
        group(environment)
            .debug_selector(|| "add-mass-source".into())
            .child(hint(name, environment))
            .children(search)
            .child(list)
            .children(empty.then(|| hint(none, environment)))
            .children(more.then(|| {
                hint(
                    "Only the latest are listed. Type a title or date to find another.",
                    environment,
                )
            }))
            .into_any_element()
    }

    /// What the copy would keep, leave to finish and leave behind.
    fn render_preview(
        &mut self,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let way = self.way(cx);
        let from = self.from.filter(|_| way != Start::Template)?;
        let ranking = self.ranking(cx);
        let records = self.saving.store.read(cx).records();
        let language = self.spoken(cx);
        let deriving = self.deriving(cx);
        let template = deriving.then(|| self.derived_from(&ranking)).flatten();
        let now = records.plans.plan(from.id).ok()?.revision();
        let celebration = records.plans.celebration(self.celebration).ok()?;
        let key = Previewed {
            start: way,
            from: from.id,
            revision: now,
            celebration: celebration.revision(),
            language,
            template,
        };
        if self.preview.as_ref().is_none_or(|(last, _)| *last != key) {
            let said = match (way, deriving) {
                (Start::Reuse, _) => {
                    let into = ReuseTarget::Existing(self.celebration);
                    copy::preview_reuse(&records.plans, from.id, into)
                }
                (_, false) => copy::preview_duplicate(&records.plans, from.id),
                (_, true) => {
                    let choices = self.choices.as_ref().and_then(|read| read.as_ref().ok());
                    choices.zip(template).and_then(|(choices, template)| {
                        let template = choices.templates.template(template).ok()?;
                        let sung = self.sung(language, cx);
                        let derivation = records.plans.derive(
                            from.id,
                            template,
                            |arrangement, _| sung.contains(&arrangement),
                            &choices.latest,
                            fresh_entity,
                        );
                        let source = records.plans.plan(from.id).ok()?;
                        Some(summary::derived(source, &derivation.ok()?, language))
                    })
                }
            };
            self.preview = Some((key, said));
        }
        let (_, said) = self.preview.as_ref()?;
        let said = summary::render(said.as_ref()?, summary::BEFORE, environment);
        Some(
            said.debug_selector(|| "add-mass-kept".into())
                .into_any_element(),
        )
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
        let deriving = self.deriving(cx);
        let chosen = match deriving {
            true => self.derived_from(&ranking),
            false => self.chosen(&ranking),
        };
        let ids: Vec<MassTemplateId> = ranking.entries.iter().map(|entry| entry.template).collect();
        let said = match &self.choices {
            Some(Ok(_)) if deriving && ranking.entries.is_empty() => {
                let language = self.spoken(cx);
                format!("No {language} template yet, so this can\u{2019}t be duplicated into it.")
            }
            None => "Reading the templates\u{2026}".to_owned(),
            Some(Err(message)) if deriving => message.to_string(),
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
        let empty = (!deriving).then(|| Choice::new(EMPTY_START));
        let names: Vec<Choice> = names.map(Choice::new).chain(empty).collect();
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
                    changed(form, cx);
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

    fn saving(&self) -> &Saving {
        &self.saving
    }

    fn saving_mut(&mut self) -> &mut Saving {
        &mut self.saving
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.submit(window, cx);
    }

    /// Shows what is stored now, so that the next press is about that.
    fn refused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let records = self.saving.store.read(cx).records();
        let from = self.from.map(|from| from.id);
        let from = from.filter(|id| records.plans.plan(*id).is_ok());
        let mut date = None;
        if let Ok(found) = records.plans.celebration(self.celebration) {
            self.shown = found.revision();
            self.context = found.context();
            self.title.clone_from(&found.details().title);
            date = Some(found.details().date);
        }
        if date.is_some() {
            self.when.set_date(date, window, cx);
        }
        match from {
            Some(plan) => self.fill(plan, window, cx),
            // Nothing in the list may look chosen for a plan that is gone.
            None if self.from.is_some() => {
                self.from = None;
                self.pin = None;
                self.sources = SelectionState::new(Vec::new(), None, cx);
            }
            None => {}
        }
        cx.notify();
    }

    fn unsaved(&self) -> String {
        format!("The new Mass of {} isn\u{2019}t saved.", self.title)
    }
}
