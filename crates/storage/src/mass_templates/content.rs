//! The stored form of one Mass template revision.
//!
//! One JSON object with a fixed key order and no whitespace, made from private
//! serde mirrors so the domain needs no serde. Reading rebuilds every value
//! through the domain constructors and accepts only the exact bytes this build
//! writes, so an unknown field, name or version, or a value the domain refuses,
//! is damage and never a default.
//!
//! Reference checks search this text for `"id":"…"`, `"arrangement":"…"`,
//! `"response_prayer":{"entry":"…"}` and `"general_presentation":{"entry":"…"}`,
//! so those keys keep their meaning.

use domain::mass_planning::{
    ConditionalRule, LiturgicalDay, ReadingExchanges, ReadingRole, Requirement, RuleMode, Season,
    TemplateDetails, TemplateItem, TemplateItemKind,
};
use domain::mass_sections::{MassSections, SectionDraft};
use serde::{Deserialize, Serialize};

use super::MassTemplateContent;
use crate::reusable_content::response_content::{StoredExchange, exchange_of, exchanges};

/// The only document form this build writes and reads.
const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    name: String,
    details: Details,
    sections: Vec<Section>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Details {
    purpose: Option<String>,
    days: Vec<Day>,
    seasons: Vec<SeasonName>,
    response_header: Option<String>,
    psalm_header: Option<String>,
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
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Need {
    Required,
    Optional,
    Always,
    Conditional {
        mode: Mode,
        days: Vec<Day>,
        seasons: Vec<SeasonName>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Kind {
    SongSlot {
        moment: String,
    },
    ReadingSlot {
        role: ReadingName,
        // A slot without exchanges keeps the form it had before it could hold
        // them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        opening: Vec<StoredExchange>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        closing: Vec<StoredExchange>,
    },
    Song {
        arrangement: String,
    },
    ResponsePrayer {
        entry: String,
    },
    GeneralPresentation {
        entry: String,
    },
    Hold,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    IncludeOnlyOn,
    OmitOn,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Day {
    Sunday,
    Solemnity,
    Feast,
    Weekday,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SeasonName {
    Advent,
    Christmas,
    OrdinaryTime,
    Lent,
    Easter,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)] // The stored names are the roles' own.
pub(crate) enum ReadingName {
    FirstReading,
    ResponsorialPsalm,
    SecondReading,
    GospelAcclamation,
    Gospel,
}

pub(crate) fn day(value: &LiturgicalDay) -> Day {
    match value {
        LiturgicalDay::Sunday => Day::Sunday,
        LiturgicalDay::Solemnity => Day::Solemnity,
        LiturgicalDay::Feast => Day::Feast,
        LiturgicalDay::Weekday => Day::Weekday,
    }
}

pub(crate) fn liturgical_day(value: Day) -> LiturgicalDay {
    match value {
        Day::Sunday => LiturgicalDay::Sunday,
        Day::Solemnity => LiturgicalDay::Solemnity,
        Day::Feast => LiturgicalDay::Feast,
        Day::Weekday => LiturgicalDay::Weekday,
    }
}

pub(crate) fn season_name(value: &Season) -> SeasonName {
    match value {
        Season::Advent => SeasonName::Advent,
        Season::Christmas => SeasonName::Christmas,
        Season::OrdinaryTime => SeasonName::OrdinaryTime,
        Season::Lent => SeasonName::Lent,
        Season::Easter => SeasonName::Easter,
    }
}

pub(crate) fn season(value: SeasonName) -> Season {
    match value {
        SeasonName::Advent => Season::Advent,
        SeasonName::Christmas => Season::Christmas,
        SeasonName::OrdinaryTime => Season::OrdinaryTime,
        SeasonName::Lent => Season::Lent,
        SeasonName::Easter => Season::Easter,
    }
}

pub(crate) fn need(requirement: &Requirement) -> Need {
    match requirement {
        Requirement::Required => Need::Required,
        Requirement::Optional => Need::Optional,
        Requirement::Always => Need::Always,
        Requirement::Conditional(rule) => Need::Conditional {
            mode: match rule.mode() {
                RuleMode::IncludeOnlyOn => Mode::IncludeOnlyOn,
                RuleMode::OmitOn => Mode::OmitOn,
            },
            days: rule.days().iter().map(day).collect(),
            seasons: rule.seasons().iter().map(season_name).collect(),
        },
    }
}

pub(crate) fn requirement(need: Need) -> Option<Requirement> {
    Some(match need {
        Need::Required => Requirement::Required,
        Need::Optional => Requirement::Optional,
        Need::Always => Requirement::Always,
        Need::Conditional {
            mode,
            days,
            seasons,
        } => {
            let mode = match mode {
                Mode::IncludeOnlyOn => RuleMode::IncludeOnlyOn,
                Mode::OmitOn => RuleMode::OmitOn,
            };
            let days = days.into_iter().map(liturgical_day);
            let seasons = seasons.into_iter().map(season);
            Requirement::Conditional(ConditionalRule::new(mode, days, seasons).ok()?)
        }
    })
}

pub(crate) fn reading_name(role: ReadingRole) -> ReadingName {
    match role {
        ReadingRole::FirstReading => ReadingName::FirstReading,
        ReadingRole::ResponsorialPsalm => ReadingName::ResponsorialPsalm,
        ReadingRole::SecondReading => ReadingName::SecondReading,
        ReadingRole::GospelAcclamation => ReadingName::GospelAcclamation,
        ReadingRole::Gospel => ReadingName::Gospel,
    }
}

pub(crate) fn reading_role(name: ReadingName) -> ReadingRole {
    match name {
        ReadingName::FirstReading => ReadingRole::FirstReading,
        ReadingName::ResponsorialPsalm => ReadingRole::ResponsorialPsalm,
        ReadingName::SecondReading => ReadingRole::SecondReading,
        ReadingName::GospelAcclamation => ReadingRole::GospelAcclamation,
        ReadingName::Gospel => ReadingRole::Gospel,
    }
}

fn kind_of(kind: &TemplateItemKind) -> Kind {
    match kind {
        TemplateItemKind::SongSlot { moment } => Kind::SongSlot {
            moment: moment.clone(),
        },
        TemplateItemKind::ReadingSlot { role, exchanges } => Kind::ReadingSlot {
            role: reading_name(*role),
            opening: exchanges.opening.iter().map(exchange_of).collect(),
            closing: exchanges.closing.iter().map(exchange_of).collect(),
        },
        TemplateItemKind::Song { arrangement } => Kind::Song {
            arrangement: arrangement.to_string(),
        },
        TemplateItemKind::ResponsePrayer { entry } => Kind::ResponsePrayer {
            entry: entry.to_string(),
        },
        TemplateItemKind::GeneralPresentation { entry } => Kind::GeneralPresentation {
            entry: entry.to_string(),
        },
        TemplateItemKind::Hold => Kind::Hold,
    }
}

fn item_kind(kind: Kind) -> Option<TemplateItemKind> {
    Some(match kind {
        Kind::SongSlot { moment } => TemplateItemKind::SongSlot { moment },
        Kind::ReadingSlot {
            role,
            opening,
            closing,
        } => TemplateItemKind::ReadingSlot {
            role: reading_role(role),
            exchanges: ReadingExchanges {
                opening: exchanges(opening)?,
                closing: exchanges(closing)?,
            },
        },
        Kind::Song { arrangement } => TemplateItemKind::Song {
            arrangement: arrangement.parse().ok()?,
        },
        Kind::ResponsePrayer { entry } => TemplateItemKind::ResponsePrayer {
            entry: entry.parse().ok()?,
        },
        Kind::GeneralPresentation { entry } => TemplateItemKind::GeneralPresentation {
            entry: entry.parse().ok()?,
        },
        Kind::Hold => TemplateItemKind::Hold,
    })
}

/// The stored text of a template state, or `None` if it cannot be written.
pub(super) fn encode(content: &MassTemplateContent) -> Option<String> {
    let details = &content.details;
    let item = |item: &TemplateItem| Item {
        id: item.id().to_string(),
        title: item.title().to_owned(),
        requirement: need(item.requirement()),
        kind: kind_of(item.kind()),
    };
    let document = Document {
        schema_version: SCHEMA_VERSION,
        name: content.name.clone(),
        details: Details {
            purpose: details.purpose.clone(),
            days: details.days.iter().map(day).collect(),
            seasons: details.seasons.iter().map(season_name).collect(),
            response_header: details.response_header.clone(),
            psalm_header: details.psalm_header.clone(),
        },
        sections: content
            .sections
            .sections()
            .iter()
            .map(|section| Section {
                id: section.id().to_string(),
                label: section.label().to_owned(),
                items: section.items().iter().map(item).collect(),
            })
            .collect(),
    };
    serde_json::to_string(&document).ok()
}

/// The content of a stored document, or `None` when it is damaged. The rules
/// that need the library, such as blank names, are the caller's to check.
pub(super) fn decode(text: &str) -> Option<MassTemplateContent> {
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
            let item = TemplateItem::new(
                item.id.parse().ok()?,
                &item.title,
                requirement(item.requirement)?,
                item_kind(item.kind)?,
            )
            .ok()?;
            sections.add_item(section, index, item).ok()?;
        }
    }
    let details = document.details;
    let content = MassTemplateContent {
        name: document.name,
        details: TemplateDetails {
            purpose: details.purpose,
            days: details.days.into_iter().map(liturgical_day).collect(),
            seasons: details.seasons.into_iter().map(season).collect(),
            response_header: details.response_header,
            psalm_header: details.psalm_header,
        },
        sections,
    };
    // Only the canonical bytes are accepted.
    (encode(&content)? == text).then_some(content)
}
