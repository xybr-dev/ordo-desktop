//! **Duplicate a Mass here** and **Reuse an earlier plan**: the plans that can
//! be copied, what a copy would hold, and the write that makes it
//! (Decisions 81 and 288).

use std::{collections::BTreeSet, rc::Rc};

use domain::{
    civil::{CivilDate, CivilTime},
    identity::{ArrangementId, CelebrationId, MassPlanId, MassTemplateId, RevisionId},
    mass_planning::{
        MassPlan, MassPlans, MassTemplate, NewPlan, NewValue, PlanReuse, ReuseTarget, Schedule,
    },
    song_library::{SongLibrary, match_key},
};
use gpui::{App, Entity, SharedString};
use storage::{MadeInStep, MassPlanContent};

use super::{
    super::{
        MassesSource, model,
        store::{
            MassesStore, PlanChoices, Records, UNREADABLE, changed_since, read, refusal,
            refused_plan,
        },
    },
    summary::{self, Summary},
    when::both_clocks,
};
use crate::songs::{LibraryStore, store::fresh_entity};

/// Earlier plans listed at once: about a screenful. Typing narrows the rest.
pub(super) const SOURCES: usize = 8;

/// A plan and the revision of it that the operator was shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Shown {
    pub id: MassPlanId,
    pub revision: RevisionId,
}

/// `06:00 · Cebuano · Koro San Roque · Fr. Jun`.
pub(super) fn plan_label(plan: &MassPlan, choir: Option<&str>) -> String {
    let time = plan.schedule().time;
    let choir = choir.unwrap_or(model::NO_CHOIR);
    let presider = plan.details().presider.as_deref();
    let presider = presider.unwrap_or("No presider");
    format!(
        "{time} \u{b7} {} \u{b7} {choir} \u{b7} {presider}",
        plan.language()
    )
}

/// What sentences call the records, as the lists do.
pub(super) fn listing(
    store: &Entity<MassesStore>,
    library: &Entity<LibraryStore>,
    today: CivilDate,
    cx: &App,
) -> Rc<model::Listing> {
    let choirs = model::choirs(library.read(cx).library());
    model::listing(store.read(cx).records(), today, choirs)
}

/// The other Mass of `celebration` at the same date and time, told in words.
pub(super) fn same_time(
    records: &Records,
    library: &SongLibrary,
    celebration: CelebrationId,
    date: CivilDate,
    time: CivilTime,
) -> Option<String> {
    let other = records.plans.plans_of(celebration).find(|plan| {
        let schedule = plan.schedule();
        !plan.archive_state().is_archived() && schedule.date == date && schedule.time == time
    })?;
    // An archived Choir is still the one that sings it.
    let id = other.details().choir;
    let named = id.and_then(|id| library.choirs().find(|choir| choir.id() == id));
    let choir = named.map_or(model::NO_CHOIR, |choir| choir.name());
    let presider = other.details().presider.as_deref();
    let presider = presider.map_or_else(String::new, |name| format!(", {name}"));
    Some(format!(
        "There is already a {} Mass on {}: {}, {choir}{presider}. You can still add this one.",
        both_clocks(time),
        model::day(date, true),
        other.language(),
    ))
}

pub(super) fn archived(records: &Records, plan: &MassPlan) -> bool {
    let celebration = records.plans.celebration(plan.celebration());
    plan.archive_state().is_archived()
        || celebration.is_ok_and(|found| found.archive_state().is_archived())
}

/// The plans of `celebration` to duplicate, earliest first.
pub(super) fn here(
    records: &Records,
    celebration: CelebrationId,
) -> impl Iterator<Item = &MassPlan> {
    let mut plans: Vec<&MassPlan> = records
        .plans
        .plans_of(celebration)
        .filter(|plan| !plan.archive_state().is_archived())
        .collect();
    plans.sort_by_key(|plan| (plan.schedule().date, plan.schedule().time, plan.id()));
    plans.into_iter()
}

/// The plans of other Celebrations whose title or date holds `query`, latest
/// first, the archived ones marked.
pub(super) fn earlier<'a>(
    records: &'a Records,
    celebration: CelebrationId,
    query: &str,
) -> Vec<&'a MassPlan> {
    let query = match_key(query);
    let mut plans: Vec<&MassPlan> = records
        .plans
        .plans()
        .filter(|plan| plan.celebration() != celebration)
        .filter(|plan| {
            let Ok(of) = records.plans.celebration(plan.celebration()) else {
                return false;
            };
            let details = of.details();
            let said = format!("{} {}", details.title, model::day(details.date, true));
            query.is_empty()
                || match_key(&said).contains(&query)
                || match_key(&details.date.to_string()).contains(&query)
        })
        .collect();
    plans.sort_by_key(|plan| (plan.schedule().date, plan.schedule().time, plan.id()));
    plans.reverse();
    plans
}

/// A plan that stands for `celebration` while a copy is only being worked out.
fn pretend(plans: &MassPlans, celebration: CelebrationId) -> Option<NewPlan> {
    let date = plans.celebration(celebration).ok()?.details().date;
    Some(NewPlan {
        id: MassPlanId::from_entity(fresh_entity()),
        revision: RevisionId::from_entity(fresh_entity()),
        schedule: Schedule {
            date,
            time: CivilTime::new(0, 0).ok()?,
            anticipated: false,
        },
        choir: NewValue::Keep,
        presider: NewValue::Keep,
        location: NewValue::Keep,
    })
}

/// What duplicating `from` in its own language would hold.
pub(super) fn preview_duplicate(plans: &MassPlans, from: MassPlanId) -> Option<Summary> {
    let mut plans = plans.clone();
    let of = plans.plan(from).ok()?.celebration();
    let new = pretend(&plans, of)?;
    let copy = plans.duplicate(from, new, fresh_entity).ok()?;
    Some(summary::duplicated(copy))
}

/// What reusing `from` for `target` would hold.
pub(super) fn preview_reuse(
    plans: &MassPlans,
    from: MassPlanId,
    target: ReuseTarget,
) -> Option<Summary> {
    let mut plans = plans.clone();
    let shown = plans.plan(from).ok()?.revision();
    let (target, new) = match target {
        ReuseTarget::Existing(id) => (ReuseTarget::Existing(id), pretend(&plans, id)?),
        ReuseTarget::New {
            id,
            revision,
            details,
        } => {
            plans.create_celebration(id, revision, details).ok()?;
            (ReuseTarget::Existing(id), pretend(&plans, id)?)
        }
    };
    let made = new.id;
    let reuse = PlanReuse {
        source: from,
        shown,
        new,
    };
    let summaries = plans
        .reuse_together(target, vec![reuse], fresh_entity)
        .ok()?;
    let copy = plans.plan(made).ok()?;
    Some(summary::reused(copy, summaries.first()?))
}

/// Refuses when the Celebration `id` is not as it was shown.
pub(super) fn same_celebration(
    records: &Records,
    id: CelebrationId,
    shown: RevisionId,
) -> Result<(), SharedString> {
    let found = records.plans.celebration(id);
    let found = found.map_err(|_| "The Celebration is no longer there to use.")?;
    if found.revision() != shown {
        return Err(changed_since(&found.details().title));
    }
    Ok(())
}

/// Refuses when the plan to copy, which sentences call `name`, is not as it was
/// shown.
pub(super) fn same_plan(records: &Records, shown: Shown, name: &str) -> Result<(), SharedString> {
    let name = model::capitalized(name);
    let found = records.plans.plan(shown.id);
    let found = found.map_err(|_| format!("{name} can\u{2019}t be read any more."))?;
    if found.revision() != shown.revision {
        return Err(changed_since(&name));
    }
    Ok(())
}

/// The templates and newest words, for a plan built from a template.
pub(super) async fn choices(source: &dyn MassesSource) -> Result<PlanChoices, SharedString> {
    let choices = source.choices().await;
    choices.map_err(|_| "The Mass templates couldn\u{2019}t be read.".into())
}

/// The template chosen, if it is still there.
pub(super) fn template_of(
    choices: &PlanChoices,
    id: MassTemplateId,
) -> Result<&MassTemplate, SharedString> {
    let template = choices.templates.template(id);
    template.map_err(|_| "That template is no longer there. Choose another.".into())
}

/// How the copy of a Mass of the same Celebration is made.
pub(super) enum Way {
    /// Another Mass of the same Celebration in the same language.
    Duplicate,
    /// The same in another language, from a template.
    Derive {
        template: MassTemplateId,
        language: &'static str,
        /// The Arrangements sung in `language`.
        sung: BTreeSet<ArrangementId>,
    },
}

/// One copy to make, as the form showed it.
pub(super) struct Job {
    pub way: Way,
    pub from: Shown,
    /// What sentences call the source.
    pub name: String,
    pub celebration: CelebrationId,
    pub celebration_shown: RevisionId,
    pub new: NewPlan,
}

/// Makes the copy by the domain's rules and writes it, unless the source or the
/// Celebration has changed since it was shown.
pub(super) async fn copy(
    source: Rc<dyn MassesSource>,
    job: Job,
) -> Result<(MassPlanId, MadeInStep, Summary), SharedString> {
    let records = read(source.as_ref()).await.map_err(|_| UNREADABLE)?;
    same_celebration(&records, job.celebration, job.celebration_shown)?;
    same_plan(&records, job.from, &job.name)?;
    let Job {
        way,
        from,
        celebration,
        new,
        ..
    } = job;
    let mut plans: MassPlans = records.plans.clone();
    let (content, said) = match way {
        Way::Duplicate => {
            let made = plans.duplicate(from.id, new, fresh_entity);
            let made = made.map_err(refused_plan)?;
            (MassPlanContent::from(made), summary::duplicated(made))
        }
        Way::Derive {
            template,
            language,
            sung,
        } => {
            let choices = choices(source.as_ref()).await?;
            let template = template_of(&choices, template)?;
            let derivation = plans.derive(
                from.id,
                template,
                |arrangement, _| sung.contains(&arrangement),
                &choices.latest,
                fresh_entity,
            );
            let derivation = derivation.map_err(refused_plan)?;
            let old = plans.plan(from.id).map_err(refused_plan)?;
            let said = summary::derived(old, &derivation, language);
            let made = plans.create_derived(&derivation, new);
            (MassPlanContent::from(made.map_err(refused_plan)?), said)
        }
    };
    let added = source.add_plan(celebration, content).await;
    let (record, made) = added.map_err(refusal)?;
    Ok((record.plan.id(), made, said))
}
