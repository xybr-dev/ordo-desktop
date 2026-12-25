//! What differs between two states of a template, in words, and the words of
//! its History rows. Pure functions, so they run off the GPUI thread.

use std::{collections::BTreeSet, fmt::Display};

use domain::mass_planning::{
    ConditionalRule, ReadingRole, Requirement, RuleMode, TemplateItem, TemplateItemKind,
};
use domain::mass_sections::MassSection;
use storage::MassTemplateContent;

use crate::masses::templates::cards::{day_label, season_label};

/// Which part of a template a difference is in.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Area {
    Name,
    Details,
    Sections,
    Items,
    Rules,
}

/// One difference, said as this version has it and as the other state has it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Difference {
    pub area: Area,
    pub words: String,
}

fn quoted(text: Option<&str>) -> String {
    text.map_or_else(
        || "none".to_owned(),
        |text| format!("\u{201c}{text}\u{201d}"),
    )
}

fn listed<T>(named: impl IntoIterator<Item = T>) -> String
where
    T: Display,
{
    let named: Vec<String> = named.into_iter().map(|one| one.to_string()).collect();
    if named.is_empty() {
        "none".to_owned()
    } else {
        named.join(", ")
    }
}

fn role(role: ReadingRole) -> &'static str {
    match role {
        ReadingRole::FirstReading => "First Reading",
        ReadingRole::ResponsorialPsalm => "Responsorial Psalm",
        ReadingRole::SecondReading => "Second Reading",
        ReadingRole::GospelAcclamation => "Gospel Acclamation",
        ReadingRole::Gospel => "Gospel",
    }
}

fn kind(kind: &TemplateItemKind) -> String {
    match kind {
        TemplateItemKind::SongSlot { moment } => format!("Song slot ({moment})"),
        TemplateItemKind::ReadingSlot { role: of, .. } => {
            format!("Reading slot ({})", role(*of))
        }
        TemplateItemKind::Song { .. } => "Song".to_owned(),
        TemplateItemKind::ResponsePrayer { .. } => "Response sequence".to_owned(),
        TemplateItemKind::GeneralPresentation { .. } => "General Presentation".to_owned(),
        TemplateItemKind::Hold => "Hold".to_owned(),
    }
}

fn rule(rule: &ConditionalRule) -> String {
    let days = rule.days().iter().copied().map(day_label);
    let named: Vec<_> = days
        .chain(rule.seasons().iter().copied().map(season_label))
        .collect();
    let mode = match rule.mode() {
        RuleMode::IncludeOnlyOn => "Included only on",
        RuleMode::OmitOn => "Omitted on",
    };
    format!("{mode} {}", named.join(" or "))
}

fn requirement(requirement: &Requirement) -> String {
    match requirement {
        Requirement::Required => "Required".to_owned(),
        Requirement::Optional => "Optional".to_owned(),
        Requirement::Always => "Always".to_owned(),
        Requirement::Conditional(of) => rule(of),
    }
}

/// An item and the section it is in.
struct Placed<'a> {
    section: &'a MassSection<TemplateItem>,
    item: &'a TemplateItem,
}

fn placed(content: &MassTemplateContent) -> Vec<Placed<'_>> {
    let sections = content.sections.sections().iter();
    sections
        .flat_map(|section| {
            let items = section.items().iter();
            items.map(move |item| Placed { section, item })
        })
        .collect()
}

/// The members of `order` that are also in `other`, in the order `order` has
/// them.
fn shared<T: Copy + Ord>(order: &[T], other: &[T]) -> Vec<T> {
    let other: BTreeSet<T> = other.iter().copied().collect();
    order
        .iter()
        .copied()
        .filter(|id| other.contains(id))
        .collect()
}

fn details(version: &MassTemplateContent, other: &MassTemplateContent, side: &str) -> Vec<String> {
    let (a, b) = (&version.details, &other.details);
    let mut found = Vec::new();
    let texts = [
        ("Purpose", &a.purpose, &b.purpose),
        ("Response header", &a.response_header, &b.response_header),
        ("Psalm header", &a.psalm_header, &b.psalm_header),
    ];
    for (label, a, b) in texts {
        if a != b {
            found.push(format!(
                "{label}: {} in this version, {} {side}",
                quoted(a.as_deref()),
                quoted(b.as_deref())
            ));
        }
    }
    if a.days != b.days {
        found.push(format!(
            "Recommended days: {} in this version, {} {side}",
            listed(a.days.iter().copied().map(day_label)),
            listed(b.days.iter().copied().map(day_label))
        ));
    }
    if a.seasons != b.seasons {
        found.push(format!(
            "Recommended seasons: {} in this version, {} {side}",
            listed(a.seasons.iter().copied().map(season_label)),
            listed(b.seasons.iter().copied().map(season_label))
        ));
    }
    found
}

fn sections(version: &MassTemplateContent, other: &MassTemplateContent, side: &str) -> Vec<String> {
    let (a, b) = (version.sections.sections(), other.sections.sections());
    let mut found = Vec::new();
    for section in a {
        match b.iter().find(|held| held.id() == section.id()) {
            None => found.push(format!(
                "Section {} is in this version only",
                quoted(Some(section.label()))
            )),
            Some(held) if held.label() != section.label() => found.push(format!(
                "Section name: {} in this version, {} {side}",
                quoted(Some(section.label())),
                quoted(Some(held.label()))
            )),
            Some(_) => {}
        }
    }
    for section in b {
        if a.iter().all(|held| held.id() != section.id()) {
            found.push(format!(
                "Section {} is {side} only",
                quoted(Some(section.label()))
            ));
        }
    }
    let ids = |all: &[MassSection<TemplateItem>]| all.iter().map(|s| s.id()).collect::<Vec<_>>();
    let (first, second) = (ids(a), ids(b));
    if shared(&first, &second) != shared(&second, &first) {
        found.push(format!(
            "Section order in this version: {}",
            listed(a.iter().map(|section| section.label()))
        ));
    }
    found
}

/// Every difference of `version` from `other`, which the lines call `side`
/// (`now`, or `before`).
pub(super) fn differences(
    version: &MassTemplateContent,
    other: &MassTemplateContent,
    side: &str,
) -> Vec<Difference> {
    let mut found = Vec::new();
    let mut add = |area, words| found.push(Difference { area, words });
    if version.name != other.name {
        add(
            Area::Name,
            format!(
                "Name: {} in this version, {} {side}",
                quoted(Some(&version.name)),
                quoted(Some(&other.name))
            ),
        );
    }
    for words in details(version, other, side) {
        add(Area::Details, words);
    }
    for words in sections(version, other, side) {
        add(Area::Sections, words);
    }
    let (a, b) = (placed(version), placed(other));
    for one in &a {
        let title = quoted(Some(one.item.title()));
        let Some(held) = b.iter().find(|held| held.item.id() == one.item.id()) else {
            add(
                Area::Items,
                format!(
                    "Item {title} in {} is in this version only",
                    one.section.label()
                ),
            );
            continue;
        };
        if one.item.title() != held.item.title() {
            add(
                Area::Items,
                format!(
                    "Item name: {title} in this version, {} {side}",
                    quoted(Some(held.item.title()))
                ),
            );
        }
        if one.section.id() != held.section.id() {
            add(
                Area::Items,
                format!(
                    "Item {title} is in {} in this version, {} {side}",
                    one.section.label(),
                    held.section.label()
                ),
            );
        }
        if one.item.kind() != held.item.kind() {
            let (this, that) = (kind(one.item.kind()), kind(held.item.kind()));
            let words = if this == that {
                format!("Item {title}: its {this} differs in this version")
            } else {
                format!("Item {title}: {this} in this version, {that} {side}")
            };
            add(Area::Items, words);
        }
        if one.item.requirement() != held.item.requirement() {
            add(
                Area::Rules,
                format!(
                    "Item {title}: {} in this version, {} {side}",
                    requirement(one.item.requirement()),
                    requirement(held.item.requirement())
                ),
            );
        }
    }
    for held in &b {
        if a.iter().all(|one| one.item.id() != held.item.id()) {
            add(
                Area::Items,
                format!(
                    "Item {} in {} is {side} only",
                    quoted(Some(held.item.title())),
                    held.section.label()
                ),
            );
        }
    }
    for section in version.sections.sections() {
        let Some(held) = other.sections.section(section.id()) else {
            continue;
        };
        let ids = |of: &MassSection<TemplateItem>| {
            of.items().iter().map(TemplateItem::id).collect::<Vec<_>>()
        };
        let (first, second) = (ids(section), ids(held));
        if shared(&first, &second) != shared(&second, &first) {
            add(
                Area::Items,
                format!(
                    "Item order in {} in this version: {}",
                    section.label(),
                    listed(section.items().iter().map(TemplateItem::title))
                ),
            );
        }
    }
    found
}

/// What one saved edit changed, for its History row.
pub(super) fn summary(before: &MassTemplateContent, after: &MassTemplateContent) -> &'static str {
    let areas: BTreeSet<Area> = differences(after, before, "before")
        .into_iter()
        .map(|difference| difference.area)
        .collect();
    let mut areas = areas.into_iter();
    match (areas.next(), areas.next()) {
        (None, _) => "Saved without changes",
        (Some(Area::Name), None) => "Renamed the template",
        (Some(Area::Details), None) => "Edited details",
        (Some(Area::Sections), None) => "Edited sections",
        (Some(Area::Items), None) => "Edited items",
        (Some(Area::Rules), None) => "Changed when an item is included",
        _ => "Several changes",
    }
}
