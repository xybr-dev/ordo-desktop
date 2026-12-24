//! The stored form of one Mass plan revision.
//!
//! One JSON object with a fixed key order and no whitespace, made from private
//! serde mirrors so the domain needs no serde. Reading rebuilds every item
//! through `PlanItem::restore` and accepts only the exact bytes this build
//! writes. The rules that need the whole plan are `checked`'s.
//!
//! Reference checks search this text for `"id":"…"`, `"arrangement":"…"`,
//! `"choir":"…"`, `"theme":"…"` and `"source":"…"`, so those keys keep their
//! meaning.

use domain::civil::{CivilDate, CivilTime};
use domain::identity::{CelebrationId, MassItemId, MassPlanId, MassSectionId, RevisionId};
use domain::mass_planning::{
    Celebration, CopiedItem, Evaluation, Filling, HeaderChoice, HydrateCelebration, HydratePlan,
    HydrateReservedPlan, Inclusion, MassPlan, MassPlanError, MassPlans, Outcome, Override,
    PlanDetails, PlanItem, PlanItemState, Reason, Schedule, TemplateItem, TemplateProvenance,
    TitleAppearance, TitleCue,
};
use domain::mass_sections::{MassSections, SectionDraft};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::MassPlanContent;
use crate::mass_templates::content::{
    Day, Kind, Need, SeasonName, day, item_kind, kind_of, liturgical_day, need, requirement,
    season, season_name,
};
use crate::themes::content::{Fill, background_of, fill_of};

/// The only document form this build writes and reads.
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
    sections: Vec<Section>,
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
    requirement: Need,
    kind: Kind,
    inclusion: Included,
    filling: Option<Content>,
    theme: Option<String>,
    header: Header,
    needs_review: bool,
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

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Content {
    Arrangement(String),
    Reading {
        reference: Option<String>,
        text: Option<String>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Header {
    Inherit,
    Hide,
    Own(String),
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
    let content = item.item();
    Item {
        id: item.id().to_string(),
        title: content.title().to_owned(),
        requirement: need(content.requirement()),
        kind: kind_of(content.kind()),
        inclusion: included(item.inclusion()),
        filling: item.filling().map(|filling| match filling {
            Filling::Arrangement(id) => Content::Arrangement(id.to_string()),
            Filling::Reading { reference, text } => Content::Reading {
                reference: reference.clone(),
                text: text.clone(),
            },
        }),
        theme: item.theme().map(|theme| theme.to_string()),
        header: match item.header() {
            HeaderChoice::Inherit => Header::Inherit,
            HeaderChoice::Hide => Header::Hide,
            HeaderChoice::Own(text) => Header::Own(text.clone()),
        },
        needs_review: item.needs_review(),
    }
}

fn plan_item(item: Item) -> Option<PlanItem> {
    let content = TemplateItem::new(
        item.id.parse().ok()?,
        &item.title,
        requirement(item.requirement)?,
        item_kind(item.kind)?,
    )
    .ok()?;
    let filling = match item.filling {
        None => None,
        Some(Content::Arrangement(id)) => Some(Filling::Arrangement(id.parse().ok()?)),
        Some(Content::Reading { reference, text }) => Some(Filling::Reading { reference, text }),
    };
    let state = PlanItemState {
        filling,
        theme: match item.theme {
            Some(theme) => Some(theme.parse().ok()?),
            None => None,
        },
        header: match item.header {
            Header::Inherit => HeaderChoice::Inherit,
            Header::Hide => HeaderChoice::Hide,
            Header::Own(text) => HeaderChoice::Own(text),
        },
        needs_review: item.needs_review,
    };
    PlanItem::restore(CopiedItem::new(content, inclusion(item.inclusion)), state).ok()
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
) -> Result<MassPlan, MassPlanError> {
    let stored = HydratePlan {
        id,
        revision,
        celebration: celebration.id(),
        schedule: content.schedule,
        language: content.language,
        details: content.details,
        template: content.template,
        title_cue: content.title_cue,
        sections: content.sections,
    };
    let celebrations = vec![HydrateCelebration::from(celebration)];
    let library =
        MassPlans::hydrate(celebrations, vec![stored], Vec::new()).map_err(|error| error.cause)?;
    library.plan(id).cloned()
}

/// The section and item identities a stored document spells. A document this
/// build cannot read is still searched, so a damaged plan keeps its own.
pub(super) fn identities(text: &str, into: &mut HydrateReservedPlan) {
    let Ok(document) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let list = |value: &Value, key: &str| value.get(key).and_then(Value::as_array).cloned();
    let id = |value: &Value| value.get("id").and_then(Value::as_str).map(str::to_owned);
    for section in list(&document, "sections").unwrap_or_default() {
        if let Some(Ok(found)) = id(&section).map(|id| id.parse::<MassSectionId>()) {
            into.sections.push(found);
        }
        for item in list(&section, "items").unwrap_or_default() {
            if let Some(Ok(found)) = id(&item).map(|id| id.parse::<MassItemId>()) {
                into.items.push(found);
            }
        }
    }
}

/// Any Celebration serves to check a plan's own rules, because none of them
/// reads it.
pub(super) fn stand_in(id: CelebrationId, revision: RevisionId) -> Option<Celebration> {
    let date = CivilDate::parse("2000-01-01").ok()?;
    let details = domain::mass_planning::CelebrationDetails::new(date, "Celebration");
    super::celebration_content::checked(id, revision, details).ok()
}
