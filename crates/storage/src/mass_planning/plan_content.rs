//! The stored form of one Mass plan revision.
//!
//! One JSON object with a fixed key order and no whitespace, made from private
//! serde mirrors so the domain needs no serde. Reading rebuilds every item
//! through `PlanItem::restore` and accepts only the exact bytes this build
//! writes. The rules that need the whole plan are `checked`'s.
//!
//! Reference checks search this text for `"arrangement":"…"`, `"choir":"…"`,
//! `"theme":"…"` and `"source":"…"`, so those keys keep their meaning. The
//! entry delete guard searches for what `item_content` writes for a link.

use domain::civil::{CivilDate, CivilTime};
use domain::identity::{CelebrationId, MassPlanId, RevisionId};
use domain::mass_planning::{
    Celebration, Evaluation, HydrateCelebration, HydratePlan, Inclusion, LinkedEntry, MassPlan,
    MassPlanError, MassPlans, Outcome, Override, PlanDetails, PlanItem, PlanItemParts, Reason,
    Schedule, TemplateProvenance, TitleAppearance, TitleCue,
};
use domain::mass_sections::{MassSections, SectionDraft};
use domain::song_library::ArchiveState;
use serde::{Deserialize, Serialize};

use super::{MassPlanContent, item_content};
use crate::mass_templates::content::{
    Day, Need, SeasonName, day, liturgical_day, need, requirement, season, season_name,
};
use crate::themes::content::{Fill, background_of, fill_of};

/// The only document form this build writes and reads.
///
/// Parishes hold plans in this form, so it is frozen: a new field is left out
/// when empty, or the document takes a new version.
const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    schedule: When,
    language: String,
    details: Details,
    template: Option<Source>,
    title_cue: Cue,
    bindings: Vec<Binding>,
    sections: Vec<Section>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    entry: Linked,
    revision: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Linked {
    Response(String),
    Presentation(String),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct When {
    date: String,
    time: String,
    anticipated: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Details {
    choir: Option<String>,
    presider: Option<String>,
    location: Option<String>,
    notes: Option<String>,
    theme: Option<String>,
    response_header: Option<String>,
    psalm_header: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    source: String,
    revision: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cue {
    enabled: bool,
    title: Option<String>,
    appearance: Appearance,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Appearance {
    Inherit,
    Theme(String),
    Background(Fill),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {
    id: String,
    label: String,
    items: Vec<Item>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: String,
    title: String,
    own_title: bool,
    requirement: Need,
    inclusion: Included,
    theme: Option<String>,
    needs_review: bool,
    content: item_content::Content,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Included {
    outcome: Result_,
    reason: Why,
    operator: Option<Choice>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Result_ {
    Included,
    Omitted,
    Unresolved,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Why {
    Unconditional,
    Matched {
        day: Option<Day>,
        season: Option<SeasonName>,
    },
    NotMatched,
    Missing {
        day: bool,
        season: bool,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Choice {
    Include,
    Omit,
}

fn included(inclusion: Inclusion) -> Included {
    let automatic = inclusion.automatic();
    Included {
        outcome: match automatic.outcome {
            Outcome::Included => Result_::Included,
            Outcome::Omitted => Result_::Omitted,
            Outcome::Unresolved => Result_::Unresolved,
        },
        reason: match automatic.reason {
            Reason::Unconditional => Why::Unconditional,
            Reason::Matched { day: d, season: s } => Why::Matched {
                day: d.as_ref().map(day),
                season: s.as_ref().map(season_name),
            },
            Reason::NotMatched => Why::NotMatched,
            Reason::Missing { day, season } => Why::Missing { day, season },
        },
        operator: inclusion.operator().map(|choice| match choice {
            Override::Include => Choice::Include,
            Override::Omit => Choice::Omit,
        }),
    }
}

fn inclusion(stored: Included) -> Inclusion {
    let mut inclusion = Inclusion::new(Evaluation {
        outcome: match stored.outcome {
            Result_::Included => Outcome::Included,
            Result_::Omitted => Outcome::Omitted,
            Result_::Unresolved => Outcome::Unresolved,
        },
        reason: match stored.reason {
            Why::Unconditional => Reason::Unconditional,
            Why::Matched { day, season: s } => Reason::Matched {
                day: day.map(liturgical_day),
                season: s.map(season),
            },
            Why::NotMatched => Reason::NotMatched,
            Why::Missing { day, season } => Reason::Missing { day, season },
        },
    });
    inclusion.set_override(stored.operator.map(|choice| match choice {
        Choice::Include => Override::Include,
        Choice::Omit => Override::Omit,
    }));
    inclusion
}

fn item_of(item: &PlanItem) -> Item {
    Item {
        id: item.id().to_string(),
        title: item.title().for_operator().to_owned(),
        own_title: item.own_title(),
        requirement: need(item.requirement()),
        inclusion: included(item.inclusion()),
        theme: item.theme().map(|theme| theme.to_string()),
        needs_review: item.needs_review(),
        content: item_content::content_of(item.content()),
    }
}

fn binding_of((entry, revision): (&LinkedEntry, &RevisionId)) -> Binding {
    Binding {
        entry: match entry {
            LinkedEntry::Response(id) => Linked::Response(id.to_string()),
            LinkedEntry::Presentation(id) => Linked::Presentation(id.to_string()),
        },
        revision: revision.to_string(),
    }
}

fn binding(stored: Binding) -> Option<(LinkedEntry, RevisionId)> {
    let entry = match stored.entry {
        Linked::Response(id) => LinkedEntry::Response(id.parse().ok()?),
        Linked::Presentation(id) => LinkedEntry::Presentation(id.parse().ok()?),
    };
    Some((entry, stored.revision.parse().ok()?))
}

fn plan_item(item: Item) -> Option<PlanItem> {
    PlanItem::restore(PlanItemParts {
        id: item.id.parse().ok()?,
        title: item.title.into(),
        own_title: item.own_title,
        requirement: requirement(item.requirement)?,
        inclusion: inclusion(item.inclusion),
        theme: optional(item.theme)?,
        needs_review: item.needs_review,
        content: item_content::content(item.content)?,
    })
    .ok()
}

/// The stored text of a plan state, or `None` if it cannot be written.
pub(super) fn encode(content: &MassPlanContent) -> Option<String> {
    let details = &content.details;
    let cue = &content.title_cue;
    let document = Document {
        schema_version: SCHEMA_VERSION,
        schedule: When {
            date: content.schedule.date.to_string(),
            time: content.schedule.time.to_string(),
            anticipated: content.schedule.anticipated,
        },
        language: content.language.clone(),
        details: Details {
            choir: details.choir.map(|id| id.to_string()),
            presider: details.presider.clone(),
            location: details.location.clone(),
            notes: details.notes.clone(),
            theme: details.theme.map(|id| id.to_string()),
            response_header: details.response_header.clone(),
            psalm_header: details.psalm_header.clone(),
        },
        template: content.template.map(|from| Source {
            source: from.template.to_string(),
            revision: from.revision.to_string(),
        }),
        title_cue: Cue {
            enabled: cue.enabled,
            title: cue.title.clone(),
            appearance: match &cue.appearance {
                TitleAppearance::Inherit => Appearance::Inherit,
                TitleAppearance::Theme(theme) => Appearance::Theme(theme.to_string()),
                TitleAppearance::Background(background) => {
                    Appearance::Background(fill_of(background))
                }
            },
        },
        bindings: content.bindings.iter().map(binding_of).collect(),
        sections: content
            .sections
            .sections()
            .iter()
            .map(|section| Section {
                id: section.id().to_string(),
                label: section.label().to_owned(),
                items: section.items().iter().map(item_of).collect(),
            })
            .collect(),
    };
    serde_json::to_string(&document).ok()
}

/// The content of a stored document, or `None` when it is damaged.
pub(super) fn decode(text: &str) -> Option<MassPlanContent> {
    let document: Document = serde_json::from_str(text).ok()?;
    if document.schema_version != SCHEMA_VERSION {
        return None;
    }
    let mut drafts = Vec::with_capacity(document.sections.len());
    let mut items = Vec::new();
    for section in document.sections {
        let id = section.id.parse().ok()?;
        drafts.push(SectionDraft::new(id, section.label));
        items.push((id, section.items));
    }
    let mut sections = MassSections::new(drafts).ok()?;
    for (section, stored) in items {
        for (index, item) in stored.into_iter().enumerate() {
            sections.add_item(section, index, plan_item(item)?).ok()?;
        }
    }
    let schedule = document.schedule;
    let details = document.details;
    let cue = document.title_cue;
    let content = MassPlanContent {
        schedule: Schedule {
            date: CivilDate::parse(&schedule.date).ok()?,
            time: CivilTime::parse(&schedule.time).ok()?,
            anticipated: schedule.anticipated,
        },
        language: document.language,
        details: PlanDetails {
            choir: optional(details.choir)?,
            presider: details.presider,
            location: details.location,
            notes: details.notes,
            theme: optional(details.theme)?,
            response_header: details.response_header,
            psalm_header: details.psalm_header,
        },
        template: match document.template {
            Some(from) => Some(TemplateProvenance {
                template: from.source.parse().ok()?,
                revision: from.revision.parse().ok()?,
            }),
            None => None,
        },
        title_cue: TitleCue {
            enabled: cue.enabled,
            title: cue.title,
            appearance: match cue.appearance {
                Appearance::Inherit => TitleAppearance::Inherit,
                Appearance::Theme(theme) => TitleAppearance::Theme(theme.parse().ok()?),
                Appearance::Background(fill) => TitleAppearance::Background(background_of(fill)?),
            },
        },
        bindings: document
            .bindings
            .into_iter()
            .map(binding)
            .collect::<Option<_>>()?,
        sections,
    };
    // Only the canonical bytes are accepted.
    (encode(&content)? == text).then_some(content)
}

fn optional<T: std::str::FromStr>(text: Option<String>) -> Option<Option<T>> {
    match text {
        Some(text) => text.parse().ok().map(Some),
        None => Some(None),
    }
}

/// The plan the domain's rules make of a stored state, its language under
/// Ordo's name for it. `celebration` is the one the plan belongs to.
pub(super) fn checked(
    id: MassPlanId,
    revision: RevisionId,
    celebration: &Celebration,
    content: MassPlanContent,
    archive_state: ArchiveState,
) -> Result<MassPlan, MassPlanError> {
    let plans = library(id, revision, celebration, content, archive_state)?;
    plans.plan(id).cloned()
}

/// A library holding that one plan, for the domain's plan operations.
pub(super) fn library(
    id: MassPlanId,
    revision: RevisionId,
    celebration: &Celebration,
    content: MassPlanContent,
    archive_state: ArchiveState,
) -> Result<MassPlans, MassPlanError> {
    let stored = HydratePlan {
        archive_state,
        id,
        revision,
        celebration: celebration.id(),
        schedule: content.schedule,
        language: content.language,
        details: content.details,
        template: content.template,
        title_cue: content.title_cue,
        sections: content.sections,
        bindings: content.bindings,
    };
    let celebrations = vec![HydrateCelebration::from(celebration)];
    MassPlans::hydrate(celebrations, vec![stored], Vec::new()).map_err(|error| error.cause)
}

/// Any Celebration serves to check a plan's own rules, because none of them
/// reads it.
pub(super) fn stand_in(id: CelebrationId, revision: RevisionId) -> Option<Celebration> {
    let date = CivilDate::parse("2000-01-01").ok()?;
    let details = domain::mass_planning::CelebrationDetails::new(date, "Celebration");
    super::celebration_content::checked(id, revision, details, ArchiveState::Active).ok()
}
