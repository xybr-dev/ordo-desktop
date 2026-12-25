//! How a plan item reads, and what the outline can make of one.

use std::{collections::BTreeSet, rc::Rc};

use domain::{
    identity::{MassItemId, MassPlanId},
    mass_planning::{
        EntrySource, Finding, ItemContent, MassPlans, Outcome, PlanItem, PlanItemParts,
        PsalmContent, ReadingContent, Requirement, SongContent,
    },
};
use gpui::SharedString;
use ui::assets::icon;

use crate::mass_structure::{Addition, Described, Mark};

pub(in crate::masses) fn kind_of(content: &ItemContent) -> (&'static str, &'static str) {
    match content {
        ItemContent::Song(_) => ("Song", icon::MIC),
        ItemContent::Reading { .. } => ("Reading", icon::FILE_TEXT),
        ItemContent::Psalm { .. } => ("Responsorial Psalm", icon::FILE_TEXT),
        ItemContent::Response { .. } => ("Response sequence", icon::LIST),
        ItemContent::GeneralPresentation { .. } => ("General Presentation", icon::LAYOUT_GRID),
        ItemContent::Hold => ("Hold", icon::SQUARE),
        ItemContent::Blackout => ("Blackout", icon::SQUARE),
        ItemContent::CustomSequence(_) => ("Custom sequence", icon::LIST),
    }
}

pub(in crate::masses) fn requirement_word(requirement: &Requirement) -> &'static str {
    match requirement {
        Requirement::Required => "Required",
        Requirement::Optional => "Optional",
        Requirement::Conditional(_) => "Conditional",
        Requirement::Always => "Always",
    }
}

pub(in crate::masses) fn outcome_word(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Included => "Included",
        Outcome::Omitted => "Omitted",
        Outcome::Unresolved => "Unresolved",
    }
}

/// The items of the plan that a finding still asks about.
pub(super) fn needing_attention(plans: &MassPlans, plan: MassPlanId) -> BTreeSet<MassItemId> {
    let Ok(held) = plans.plan(plan) else {
        return BTreeSet::new();
    };
    let asked = |finding: Finding| {
        let id = match finding {
            Finding::ScheduleMismatch(_) => None,
            Finding::RuleChanged { item, .. }
            | Finding::Incomplete { item, .. }
            | Finding::Unresolved(item)
            | Finding::NeedsReview(item)
            | Finding::EmptySlot(item) => Some(item),
        }?;
        held.sections().item(id)?.heeds(finding).then_some(id)
    };
    let findings = plans.findings(plan).unwrap_or_default();
    findings.into_iter().filter_map(asked).collect()
}

/// How an item of a plan reads in the outline.
pub(super) fn describe(item: &PlanItem) -> Described {
    let (kind, icon) = kind_of(item.content());
    let outcome = item.inclusion().effective();
    let mark = (outcome != Outcome::Included).then(|| Mark {
        reason: outcome_word(outcome).into(),
        omitted: outcome == Outcome::Omitted,
    });
    let note = match item.requirement() {
        requirement @ (Requirement::Optional | Requirement::Conditional(_)) => {
            Some(requirement_word(requirement))
        }
        Requirement::Required | Requirement::Always => None,
    };
    Described {
        title: item.title().for_operator().to_owned().into(),
        kind,
        icon,
        note: note.filter(|_| mark.is_none()),
        mark,
    }
}

/// The item under another title, which is then the operator's own.
pub(super) fn retitle(item: &PlanItem, title: &str) -> Result<PlanItem, SharedString> {
    let parts = item.parts();
    let own_title = parts.own_title || parts.title.for_operator() != title;
    PlanItem::restore(PlanItemParts {
        title: title.into(),
        own_title,
        ..parts.clone()
    })
    .map_err(|_| "An item needs a name".into())
}

/// What the outline's **Add** offers for a plan: every kind, with nothing in it
/// yet.
pub(super) fn additions() -> Vec<Addition<PlanItem>> {
    let contents = [
        ItemContent::Song(SongContent::default()),
        ItemContent::Reading {
            role: None,
            own_exchanges: false,
            reading: ReadingContent::default(),
        },
        ItemContent::Psalm {
            header: Default::default(),
            psalm: PsalmContent::default(),
        },
        ItemContent::Response {
            header: Default::default(),
            chosen: false,
            source: EntrySource::Unset,
        },
        ItemContent::GeneralPresentation {
            context: None,
            source: EntrySource::Unset,
        },
        ItemContent::Hold,
        ItemContent::Blackout,
        ItemContent::CustomSequence(Vec::new()),
    ];
    contents
        .into_iter()
        .map(|content| {
            let (label, icon) = kind_of(&content);
            Addition {
                label,
                icon,
                make: Ok(Rc::new(move |id| {
                    PlanItem::added(id, label.into(), content.clone()).ok()
                })),
            }
        })
        .collect()
}
