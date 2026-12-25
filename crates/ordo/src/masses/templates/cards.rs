//! What each row of the list says and offers, decided apart from how it is
//! drawn.

use domain::{
    identity::{MassTemplateId, Timestamp},
    mass_planning::{LiturgicalDay, MassTemplate, Season, TemplateItemKind},
    song_library::languages,
};
use storage::MassTemplateList;
use ui::primitives::Availability;

/// The name a damaged template's row carries, its own being unreadable.
pub(crate) const DAMAGED: &str = "Template that can\u{2019}t be read";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RowAction {
    Edit,
    Duplicate,
    UseAsFallback,
    Archive,
    Restore,
    History,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub id: MassTemplateId,
    pub name: String,
    /// `None` for a damaged template.
    pub language: Option<&'static str>,
    pub damaged: bool,
    /// The fallback chip, when the template holds the role.
    pub fallback: Option<String>,
    pub archived: bool,
    /// Language, slot count, last-edited date and purpose.
    pub detail: String,
    /// The days, then the seasons, it is recommended for.
    pub applies: Vec<&'static str>,
    pub menu: Vec<(RowAction, String, Availability)>,
}

impl Row {
    /// Everything that tells this row from the others.
    pub(crate) fn accessible_name(&self) -> String {
        let mut name = format!("{}.", self.name);
        let archived = self.archived.then_some("Archived");
        let parts = self
            .fallback
            .as_deref()
            .into_iter()
            .chain(archived)
            .chain([self.detail.as_str()])
            .chain(self.applies.iter().copied());
        for part in parts.filter(|part| !part.is_empty()) {
            name.push_str(&format!(" {part}."));
        }
        name
    }
}

pub(crate) fn day_label(day: LiturgicalDay) -> &'static str {
    match day {
        LiturgicalDay::Sunday => "Sunday",
        LiturgicalDay::Solemnity => "Solemnity",
        LiturgicalDay::Feast => "Feast",
        LiturgicalDay::Weekday => "Weekday",
    }
}

pub(crate) fn season_label(season: Season) -> &'static str {
    match season {
        Season::Advent => "Advent",
        Season::Christmas => "Christmas",
        Season::OrdinaryTime => "Ordinary Time",
        Season::Lent => "Lent",
        Season::Easter => "Easter",
    }
}

/// How many Song and Reading slots a template has.
fn slots(template: &MassTemplate) -> usize {
    let items = template.sections().sections().iter();
    items
        .flat_map(|section| section.items())
        .filter(|item| {
            matches!(
                item.kind(),
                TemplateItemKind::SongSlot { .. } | TemplateItemKind::ReadingSlot { .. }
            )
        })
        .count()
}

fn action(action: RowAction) -> (RowAction, String, Availability) {
    let label = match action {
        RowAction::Edit => "Edit",
        RowAction::Duplicate => "Duplicate",
        RowAction::Archive => "Archive",
        RowAction::Restore => "Restore",
        RowAction::UseAsFallback => "Use as fallback",
        RowAction::History => "History",
    };
    (action, label.to_owned(), Availability::Available)
}

/// **Edit** where it can't be chosen, saying why.
fn no_edit(reason: &'static str) -> (RowAction, String, Availability) {
    let why = Availability::unavailable(reason);
    (RowAction::Edit, "Edit".to_owned(), why)
}

fn readable(
    template: &MassTemplate,
    edited: Timestamp,
    date: &impl Fn(Timestamp) -> String,
) -> Row {
    let language = template.language();
    let count = match slots(template) {
        1 => "1 slot".to_owned(),
        n => format!("{n} slots"),
    };
    let details = template.details();
    let mut detail = format!("{language} \u{b7} {count} \u{b7} edited {}", date(edited));
    if let Some(purpose) = &details.purpose {
        detail.push_str(&format!(" \u{b7} {purpose}"));
    }
    let days = details.days.iter().copied().map(day_label);
    let seasons = details.seasons.iter().copied().map(season_label);
    let menu = if template.is_archived() {
        vec![
            no_edit("Restore it first"),
            action(RowAction::Duplicate),
            action(RowAction::Restore),
            action(RowAction::History),
        ]
    } else {
        let role = if template.is_fallback() {
            Availability::Disabled
        } else {
            Availability::Available
        };
        vec![
            action(RowAction::Edit),
            action(RowAction::Duplicate),
            (
                RowAction::UseAsFallback,
                format!("Use as {language} fallback"),
                role,
            ),
            action(RowAction::Archive),
            action(RowAction::History),
        ]
    };
    Row {
        id: template.id(),
        name: template.name().to_owned(),
        language: Some(language),
        damaged: false,
        fallback: template
            .is_fallback()
            .then(|| format!("Fallback for {language}")),
        archived: template.is_archived(),
        detail,
        applies: days.chain(seasons).collect(),
        menu,
    }
}

/// The rows shown: readable templates by name, ignoring case, then the damaged
/// ones. A damaged template's language is unknown, so a language filter leaves
/// it out.
pub(crate) fn rows(
    list: &MassTemplateList,
    show_archived: bool,
    language: Option<&str>,
    date: impl Fn(Timestamp) -> String,
) -> Vec<Row> {
    let mut rows: Vec<Row> = list
        .templates
        .iter()
        .filter(|record| show_archived || !record.template.is_archived())
        .filter(|record| language.is_none_or(|language| record.template.language() == language))
        .map(|record| readable(&record.template, record.edited_at, &date))
        .collect();
    rows.sort_by_cached_key(|row| row.name.to_lowercase());
    let damaged = list
        .damaged
        .iter()
        .filter(|template| language.is_none() && (show_archived || !template.is_archived))
        .map(|template| {
            let restore_or_archive = if template.is_archived {
                RowAction::Restore
            } else {
                RowAction::Archive
            };
            Row {
                id: template.id,
                name: DAMAGED.to_owned(),
                language: None,
                damaged: true,
                fallback: template.is_fallback.then(|| "Fallback".to_owned()),
                archived: template.is_archived,
                detail: template
                    .edited_at
                    .map_or_else(String::new, |at| format!("edited {}", date(at))),
                applies: Vec::new(),
                menu: vec![
                    no_edit("This template can\u{2019}t be read"),
                    action(restore_or_archive),
                    action(RowAction::History),
                ],
            }
        });
    rows.extend(damaged);
    rows
}

/// The languages the templates use, archived ones included, in Ordo's order.
pub(crate) fn languages_in_use(list: &MassTemplateList) -> Vec<&'static str> {
    languages()
        .iter()
        .map(|language| language.name())
        .filter(|name| {
            list.templates
                .iter()
                .any(|record| record.template.language() == *name)
        })
        .collect()
}

/// How many templates are archived, readable or not.
pub(crate) fn archived_count(list: &MassTemplateList) -> usize {
    let readable = list.templates.iter();
    let readable = readable.filter(|record| record.template.is_archived());
    readable.count() + list.damaged.iter().filter(|t| t.is_archived).count()
}
