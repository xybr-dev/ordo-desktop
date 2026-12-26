//! What differs between two states of a template, in words, and the words of
//! its History rows. Pure functions, so they run off the GPUI thread.

use std::{collections::BTreeSet, fmt::Display};

use domain::mass_planning::{
    ConditionalRule, ReadingRole, Requirement, RuleMode, TemplateItem, TemplateItemKind,
};
use domain::mass_sections::MassSection;
use domain::reusable_content::{Exchange, PromptSpeaker, ResponseSpeaker};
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

/// One difference, as a sentence saying how this version has it and how the
/// template has it now.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Difference {
    pub area: Area,
    pub words: String,
}

fn quoted(text: Option<&str>) -> String {
    text.map_or_else(
        || "not set".to_owned(),
        |text| format!("\u{201c}{text}\u{201d}"),
    )
}

fn listed<T>(named: impl IntoIterator<Item = T>) -> String
where
    T: Display,
{
    let named: Vec<String> = named.into_iter().map(|one| one.to_string()).collect();
    if named.is_empty() {
        "not set".to_owned()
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

/// The name of what an item links, when it is known.
pub(super) type Names<'a> = dyn Fn(&TemplateItemKind) -> Option<String> + 'a;

fn kind(kind: &TemplateItemKind, names: &Names<'_>) -> String {
    let linked = |what: &str| match names(kind) {
        Some(name) => format!("{what} {}", quoted(Some(&name))),
        None => what.to_owned(),
    };
    match kind {
        TemplateItemKind::SongSlot { moment } => format!("Song slot ({moment})"),
        TemplateItemKind::ReadingSlot { role: of, .. } => {
            format!("Reading slot ({})", role(*of))
        }
        TemplateItemKind::Song { .. } => linked("Song"),
        TemplateItemKind::ResponsePrayer { .. } => linked("Response sequence"),
        TemplateItemKind::GeneralPresentation { .. } => linked("General Presentation"),
        TemplateItemKind::Hold => "Hold".to_owned(),
    }
}

/// Exchanges in order, each with who says it.
fn exchanges(all: &[Exchange]) -> String {
    let said = all.iter().map(|exchange| {
        let speaker = match exchange.response.speaker {
            ResponseSpeaker::All => "All",
            ResponseSpeaker::Choir => "Choir",
            ResponseSpeaker::Cantor => "Cantor",
        };
        let response = format!("{speaker} {}", quoted(Some(&exchange.response.text)));
        match &exchange.prompt {
            None => response,
            Some(prompt) => {
                let asker = match prompt.speaker {
                    PromptSpeaker::Priest => "Priest",
                    PromptSpeaker::Deacon => "Deacon",
                    PromptSpeaker::Lector => "Lector",
                    PromptSpeaker::Cantor => "Cantor",
                    PromptSpeaker::Commentator => "Commentator",
                };
                let asked = quoted(Some(prompt.text.for_operator()));
                format!("{asker} {asked}, {response}")
            }
        }
    });
    let said: Vec<String> = said.collect();
    if said.is_empty() {
        "none".to_owned()
    } else {
        said.join("; ")
    }
}

/// How two different kinds of one item differ, which for a Reading slot is by
/// the words said only.
fn kinds(
    title: &str,
    version: &TemplateItemKind,
    other: &TemplateItemKind,
    names: &Names<'_>,
) -> Vec<String> {
    if let (
        TemplateItemKind::ReadingSlot {
            role: of,
            exchanges: a,
        },
        TemplateItemKind::ReadingSlot {
            role: held,
            exchanges: b,
        },
    ) = (version, other)
    {
        // An exchange made again with the same words is no change.
        let mut found = Vec::new();
        if of != held {
            found.push(format!(
                "Item {title} holds the {} in this version and the {} now.",
                role(*of),
                role(*held)
            ));
        }
        let parts = [
            ("before", &a.opening, &b.opening),
            ("after", &a.closing, &b.closing),
        ];
        for (place, a, b) in parts {
            let (this, that) = (exchanges(a), exchanges(b));
            if this != that {
                found.push(format!(
                    "Said {place} the reading, item {title} has {this} in this version and \
                     {that} now."
                ));
            }
        }
        return found;
    }
    let (this, that) = (kind(version, names), kind(other, names));
    // Two links can share a name.
    vec![if this == that {
        format!("The {this} of item {title} in this version is not the one it has now.")
    } else {
        format!("Item {title} is a {this} in this version and a {that} now.")
    }]
}

fn rule(rule: &ConditionalRule) -> String {
    let days = rule.days().iter().copied().map(day_label);
    let named: Vec<_> = days
        .chain(rule.seasons().iter().copied().map(season_label))
        .collect();
    let mode = match rule.mode() {
        RuleMode::IncludeOnlyOn => "included only on",
        RuleMode::OmitOn => "omitted on",
    };
    format!("{mode} {}", named.join(" or "))
}

fn requirement(requirement: &Requirement) -> String {
    match requirement {
        Requirement::Required => "Required".to_owned(),
        Requirement::Optional => "Optional".to_owned(),
        Requirement::Always => "always included".to_owned(),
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

fn details(version: &MassTemplateContent, other: &MassTemplateContent) -> Vec<String> {
    let (a, b) = (&version.details, &other.details);
    let mut found = Vec::new();
    let texts = [
        ("purpose", &a.purpose, &b.purpose),
        ("response header", &a.response_header, &b.response_header),
        ("psalm header", &a.psalm_header, &b.psalm_header),
    ];
    for (label, a, b) in texts {
        if a != b {
            found.push(format!(
                "The {label} is {} in this version and {} now.",
                quoted(a.as_deref()),
                quoted(b.as_deref())
            ));
        }
    }
    if a.days != b.days {
        found.push(format!(
            "The recommended days are {} in this version and {} now.",
            listed(a.days.iter().copied().map(day_label)),
            listed(b.days.iter().copied().map(day_label))
        ));
    }
    if a.seasons != b.seasons {
        found.push(format!(
            "The recommended seasons are {} in this version and {} now.",
            listed(a.seasons.iter().copied().map(season_label)),
            listed(b.seasons.iter().copied().map(season_label))
        ));
    }
    found
}

fn sections(version: &MassTemplateContent, other: &MassTemplateContent) -> Vec<String> {
    let (a, b) = (version.sections.sections(), other.sections.sections());
    let mut found = Vec::new();
    for section in a {
        match b.iter().find(|held| held.id() == section.id()) {
            None => found.push(format!(
                "Section {} is in this version, but not in the template now.",
                quoted(Some(section.label()))
            )),
            Some(held) if held.label() != section.label() => found.push(format!(
                "The section {} in this version is named {} now.",
                quoted(Some(section.label())),
                quoted(Some(held.label()))
            )),
            Some(_) => {}
        }
    }
    for section in b {
        if a.iter().all(|held| held.id() != section.id()) {
            found.push(format!(
                "Section {} is in the template now, but not in this version.",
                quoted(Some(section.label()))
            ));
        }
    }
    let ids = |all: &[MassSection<TemplateItem>]| all.iter().map(|s| s.id()).collect::<Vec<_>>();
    let (first, second) = (ids(a), ids(b));
    if shared(&first, &second) != shared(&second, &first) {
        found.push(format!(
            "The order of the sections now is {}.",
            listed(b.iter().map(|section| section.label()))
        ));
    }
    found
}

/// Every difference of `version` from `other`, which the lines call now.
pub(super) fn differences(
    version: &MassTemplateContent,
    other: &MassTemplateContent,
    names: &Names<'_>,
) -> Vec<Difference> {
    let mut found = Vec::new();
    let mut add = |area, words| found.push(Difference { area, words });
    if version.name != other.name {
        add(
            Area::Name,
            format!(
                "The name is {} in this version and {} now.",
                quoted(Some(&version.name)),
                quoted(Some(&other.name))
            ),
        );
    }
    for words in details(version, other) {
        add(Area::Details, words);
    }
    for words in sections(version, other) {
        add(Area::Sections, words);
    }
    let (a, b) = (placed(version), placed(other));
    for one in &a {
        let title = quoted(Some(one.item.title()));
        let Some(held) = b.iter().find(|held| held.item.id() == one.item.id()) else {
            add(
                Area::Items,
                format!(
                    "Item {title} in {} is in this version, but not in the template now.",
                    one.section.label()
                ),
            );
            continue;
        };
        if one.item.title() != held.item.title() {
            add(
                Area::Items,
                format!(
                    "The item {title} in this version is named {} now.",
                    quoted(Some(held.item.title()))
                ),
            );
        }
        if one.section.id() != held.section.id() {
            add(
                Area::Items,
                format!(
                    "Item {title} is in {} in this version, and in {} now.",
                    one.section.label(),
                    held.section.label()
                ),
            );
        }
        if one.item.kind() != held.item.kind() {
            let found = kinds(&title, one.item.kind(), held.item.kind(), names);
            for words in found {
                add(Area::Items, words);
            }
        }
        if one.item.requirement() != held.item.requirement() {
            add(
                Area::Rules,
                format!(
                    "Item {title} is {} in this version and {} now.",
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
                    "Item {} in {} is in the template now, but not in this version.",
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
                    "The order of the items in {} now is {}.",
                    held.label(),
                    listed(held.items().iter().map(TemplateItem::title))
                ),
            );
        }
    }
    found
}

/// What one saved edit changed, for its History row.
pub(super) fn summary(before: &MassTemplateContent, after: &MassTemplateContent) -> &'static str {
    // Only the areas matter here, so nothing needs naming.
    let areas: BTreeSet<Area> = differences(after, before, &|_| None)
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

#[cfg(test)]
mod tests {
    use domain::identity::{ArrangementId, EntityId, ExchangeId, MassItemId, MassSectionId};
    use domain::mass_planning::{ReadingExchanges, TemplateDetails};
    use domain::reusable_content::{Prompt, Response};

    use super::*;

    fn entity(n: u8) -> EntityId {
        EntityId::from_random_bytes([n; 16])
    }

    fn item_id(n: u8) -> MassItemId {
        MassItemId::from_entity(entity(n))
    }

    fn item(n: u8, title: &str, requirement: Requirement, kind: TemplateItemKind) -> TemplateItem {
        TemplateItem::new(item_id(n), title, requirement, kind).expect("item")
    }

    fn hold(n: u8, title: &str) -> TemplateItem {
        item(n, title, Requirement::Always, TemplateItemKind::Hold)
    }

    fn section(n: u8) -> MassSectionId {
        MassSectionId::from_entity(entity(200 + n))
    }

    fn content(items: &[TemplateItem]) -> MassTemplateContent {
        let ids = std::array::from_fn(|at| section(at as u8));
        let mut sections = domain::mass_sections::default_sections(ids).expect("sections");
        for (at, item) in items.iter().enumerate() {
            sections
                .add_item(section(0), at, item.clone())
                .expect("item");
        }
        MassTemplateContent {
            name: "Misa".to_owned(),
            details: TemplateDetails::default(),
            sections,
        }
    }

    fn words(version: &MassTemplateContent, other: &MassTemplateContent) -> Vec<String> {
        let names = |kind: &TemplateItemKind| match kind {
            TemplateItemKind::Song { arrangement } => {
                Some(if *arrangement == ArrangementId::from_entity(entity(1)) {
                    "Gloria A".to_owned()
                } else {
                    "Gloria B".to_owned()
                })
            }
            _ => None,
        };
        differences(version, other, &names)
            .into_iter()
            .map(|difference| difference.words)
            .collect()
    }

    #[test]
    fn a_changed_name_detail_and_section_are_each_said_as_they_were_and_are() {
        let version = content(&[]);
        let mut other = version.clone();
        other.name = "Vigil".to_owned();
        other.details.purpose = Some("Sundays".to_owned());
        let id = other.sections.sections()[0].id();
        let label = other.sections.sections()[0].label().to_owned();
        other
            .sections
            .rename_section(id, "Gathering")
            .expect("name");
        assert_eq!(
            words(&version, &other),
            [
                "The name is \u{201c}Misa\u{201d} in this version and \u{201c}Vigil\u{201d} now."
                    .to_owned(),
                "The purpose is not set in this version and \u{201c}Sundays\u{201d} now."
                    .to_owned(),
                format!(
                    "The section \u{201c}{label}\u{201d} in this version is named \
                     \u{201c}Gathering\u{201d} now."
                ),
            ]
        );
    }

    #[test]
    fn a_moved_section_and_a_moved_item_are_said() {
        let version = content(&[hold(1, "One"), hold(2, "Two")]);
        let mut other = version.clone();
        other.sections.move_section(section(0), 1).expect("moved");
        other
            .sections
            .move_item(item_id(1), section(0), 1)
            .expect("moved");
        let found = words(&version, &other);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with("The order of the sections now is "));
        assert!(found[1].ends_with(" now is Two, One."), "{found:?}");
    }

    #[test]
    fn an_added_a_renamed_and_an_optional_item_are_said() {
        let slot = |requirement| {
            let kind = TemplateItemKind::SongSlot {
                moment: "Gloria".to_owned(),
            };
            item(1, "Glory", requirement, kind)
        };
        let version = content(&[slot(Requirement::Required)]);
        let other = content(&[slot(Requirement::Optional), hold(2, "Quiet")]);
        let label = version.sections.sections()[0].label().to_owned();
        assert_eq!(
            words(&version, &other),
            [
                "Item \u{201c}Glory\u{201d} is Required in this version and Optional now."
                    .to_owned(),
                format!(
                    "Item \u{201c}Quiet\u{201d} in {label} is in the template now, but not \
                     in this version."
                ),
            ]
        );
    }

    #[test]
    fn an_item_or_section_in_one_state_only_is_said_in_a_sentence() {
        let version = content(&[hold(1, "Quiet")]);
        let mut other = content(&[]);
        let id = other.sections.sections()[1].id();
        other.sections.remove_section(id).expect("removed");
        let found = words(&version, &other);
        let lost = version.sections.sections()[1].label().to_owned();
        let label = version.sections.sections()[0].label().to_owned();
        assert_eq!(
            found,
            [
                format!(
                    "Section \u{201c}{lost}\u{201d} is in this version, but not in the \
                     template now."
                ),
                format!(
                    "Item \u{201c}Quiet\u{201d} in {label} is in this version, but not in \
                     the template now."
                ),
            ]
        );
    }

    #[test]
    fn a_changed_link_names_both_arrangements() {
        let song = |n| {
            let kind = TemplateItemKind::Song {
                arrangement: ArrangementId::from_entity(entity(n)),
            };
            item(1, "Glory", Requirement::Required, kind)
        };
        assert_eq!(
            words(&content(&[song(1)]), &content(&[song(2)])),
            [
                "Item \u{201c}Glory\u{201d} is a Song \u{201c}Gloria A\u{201d} in this version \
                 and a Song \u{201c}Gloria B\u{201d} now."
            ]
        );
    }

    #[test]
    fn an_exchange_made_again_with_the_same_words_is_no_change() {
        let reading = |n| {
            let exchange = Exchange {
                id: ExchangeId::from_entity(entity(n)),
                prompt: None,
                response: Response {
                    speaker: ResponseSpeaker::All,
                    text: "Thanks be to God.".to_owned(),
                },
            };
            let kind = TemplateItemKind::ReadingSlot {
                role: ReadingRole::FirstReading,
                exchanges: ReadingExchanges {
                    opening: Vec::new(),
                    closing: vec![exchange],
                },
            };
            item(1, "Reading", Requirement::Required, kind)
        };
        let found = words(&content(&[reading(8)]), &content(&[reading(9)]));
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_changed_exchange_says_what_it_was_and_is() {
        let reading = |said: &str| {
            let exchange = Exchange {
                id: ExchangeId::from_entity(entity(9)),
                prompt: Some(Prompt {
                    speaker: PromptSpeaker::Lector,
                    text: "The word of the Lord.".into(),
                }),
                response: Response {
                    speaker: ResponseSpeaker::All,
                    text: said.to_owned(),
                },
            };
            let kind = TemplateItemKind::ReadingSlot {
                role: ReadingRole::FirstReading,
                exchanges: ReadingExchanges {
                    opening: Vec::new(),
                    closing: vec![exchange],
                },
            };
            item(1, "Reading", Requirement::Required, kind)
        };
        let found = words(
            &content(&[reading("Thanks be to God.")]),
            &content(&[reading("Salamat sa Dios.")]),
        );
        let asked = "Lector \u{201c}The word of the Lord.\u{201d}, All";
        assert_eq!(
            found,
            [format!(
                "Said after the reading, item \u{201c}Reading\u{201d} has {asked} \
                 \u{201c}Thanks be to God.\u{201d} in this version and {asked} \
                 \u{201c}Salamat sa Dios.\u{201d} now."
            )]
        );
    }
}
