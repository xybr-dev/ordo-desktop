//! **Duplicate a Mass here** and **Reuse an earlier plan**: the plans that can
//! be copied, what a copy would hold, and the write that makes it
//! (Decisions 81 and 288).

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use domain::{
    civil::CivilTime,
    identity::{ArrangementId, CelebrationId, MassPlanId, MassTemplateId, RevisionId},
    mass_planning::{MassPlan, MassPlans, NewPlan, NewValue, PlanReuse, ReuseTarget, Schedule},
    song_library::match_key,
};
use gpui::SharedString;
use storage::{MadeInStep, MassPlanContent, MassPlanReuse, ReuseInto};

use super::{
    super::{
        MassesSource, model,
        store::{Records, UNREADABLE, read, refusal, refused_plan, reuse_refusal},
    },
    summary::{self, Summary},
};
use crate::songs::store::fresh_entity;

/// Earlier plans listed at once: about a screenful. Typing narrows the rest.
pub(super) const SOURCES: usize = 8;

/// A plan and the revision of it that the operator was shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Shown {
    pub id: MassPlanId,
    pub revision: RevisionId,
}

/// One plan that can be chosen as the source.
pub(super) struct Listed {
    pub id: MassPlanId,
    pub label: String,
    /// Which Celebration it is of, for an earlier plan.
    pub about: Option<String>,
    pub archived: bool,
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

fn archived(records: &Records, plan: &MassPlan) -> bool {
    let celebration = records.plans.celebration(plan.celebration());
    plan.archive_state().is_archived()
        || celebration.is_ok_and(|found| found.archive_state().is_archived())
}

/// The plans of `celebration` to duplicate, earliest first.
pub(super) fn here<'a>(
    records: &'a Records,
    celebration: CelebrationId,
) -> impl Iterator<Item = &'a MassPlan> {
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

/// What the list of earlier plans says of one.
pub(super) fn listed_earlier(records: &Records, plan: &MassPlan, label: String) -> Listed {
    let of = records.plans.celebration(plan.celebration()).ok();
    let about = of.map(|of| {
        let details = of.details();
        format!("{} on {}", details.title, model::day(details.date, true))
    });
    Listed {
        id: plan.id(),
        label,
        about,
        archived: archived(records, plan),
    }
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
        let title = &found.details().title;
        return Err(format!(
            "{title} has changed since it was shown. Check it, then press the button again."
        )
        .into());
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
        return Err(format!(
            "{name} has changed since it was shown. Check it, then press the button again."
        )
        .into());
    }
    Ok(())
}

/// How the copy is made.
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
    /// A plan of another Celebration.
    Reuse,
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
        name,
        celebration,
        new,
        ..
    } = job;
    let mut plans: MassPlans = records.plans.clone();
    let (content, said) = match way {
        Way::Reuse => {
            let reuse = MassPlanReuse {
                source: from.id,
                shown: from.revision,
                schedule: new.schedule,
                choir: new.choir,
                presider: new.presider,
                location: new.location,
            };
            let names: BTreeMap<_, _> = [(from.id, name)].into_iter().collect();
            let into = ReuseInto::Existing(celebration);
            let done = source.reuse(into, vec![reuse]).await;
            let done = done.map_err(|error| reuse_refusal(error, &names))?;
            let (record, summary) = done.plans.first().ok_or(UNREADABLE)?;
            let said = summary::reused(&record.plan, summary);
            return Ok((record.plan.id(), done.made, said));
        }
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
            let choices = source.choices().await;
            let choices = choices.map_err(|_| "The Mass templates couldn\u{2019}t be read.")?;
            let template = choices.templates.template(template);
            let template =
                template.map_err(|_| "That template is no longer there. Choose another.")?;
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
