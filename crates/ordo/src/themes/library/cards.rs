//! What each card of the Library says and offers, decided apart from how it
//! is drawn.

use domain::{identity::ThemeId, themes::ordo_black};
use storage::ThemeList;
use ui::primitives::Availability;

/// Why the parish default cannot be archived, and what to do first.
pub(crate) const ARCHIVE_DEFAULT_REASON: &str =
    "It\u{2019}s the parish default. Set another Theme as the parish default first.";
/// The name a damaged Theme's card carries, its own name being unreadable.
pub(crate) const DAMAGED: &str = "Theme that can\u{2019}t be read";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CardAction {
    /// Opens the Theme in the editor.
    Edit,
    Rename,
    Duplicate,
    SetDefault,
    Archive,
    Restore,
    /// Gives the default role back to Ordo Black, from a damaged default.
    SetOrdoBlack,
    History,
}

impl CardAction {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Edit => "Edit",
            Self::Rename => "Rename",
            Self::Duplicate => "Duplicate",
            Self::SetDefault => "Set as parish default",
            Self::Archive => "Archive",
            Self::Restore => "Restore",
            Self::SetOrdoBlack => "Set Ordo Black as parish default",
            Self::History => "History",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Status {
    BuiltIn,
    ParishDefault,
    Degraded,
    Archived,
}

impl Status {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::BuiltIn => "Built in",
            Self::ParishDefault => "Parish default",
            Self::Degraded => "Degraded",
            Self::Archived => "Archived",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    /// `None` is Ordo Black.
    pub id: Option<ThemeId>,
    pub name: String,
    pub damaged: bool,
    pub statuses: Vec<Status>,
    /// How many Mass plans use it; a damaged card says nothing about that, nor
    /// does any before the plans are counted.
    pub usage: Option<String>,
    pub menu: Vec<(CardAction, Availability)>,
    /// The button that opens it in the editor: **View** for Ordo Black, none
    /// for an archived or damaged Theme.
    pub open: Option<&'static str>,
    /// Set for an archived Theme, which has a button instead of a menu.
    pub restore: bool,
}

impl Card {
    /// Everything that tells this card from the others.
    pub(crate) fn accessible_name(&self) -> String {
        let mut name = format!("{}.", self.name);
        for part in self
            .usage
            .iter()
            .map(String::as_str)
            .chain(self.statuses.iter().map(|status| status.label()))
        {
            name.push_str(&format!(" {part}."));
        }
        name
    }
}

fn usage(plans: usize) -> String {
    match plans {
        0 => "Not used yet".to_owned(),
        1 => "Used by 1 Mass plan".to_owned(),
        n => format!("Used by {n} Mass plans"),
    }
}

fn set_default(is_default: bool) -> (CardAction, Availability) {
    let availability = if is_default {
        Availability::Disabled
    } else {
        Availability::Available
    };
    (CardAction::SetDefault, availability)
}

fn archive(is_default: bool) -> (CardAction, Availability) {
    let availability = if is_default {
        Availability::unavailable(ARCHIVE_DEFAULT_REASON)
    } else {
        Availability::Available
    };
    (CardAction::Archive, availability)
}

/// Ordo Black's card. `list` is `None` until the Themes are read, and then
/// nothing about the default role is claimed or offered.
pub(crate) fn built_in(list: Option<&ThemeList>, plans: Option<usize>) -> Card {
    let is_default = list.is_some_and(|list| {
        !list.themes.iter().any(|theme| theme.is_parish_default)
            && !list.damaged.iter().any(|theme| theme.is_parish_default)
    });
    let mut statuses = vec![Status::BuiltIn];
    if is_default {
        statuses.push(Status::ParishDefault);
    }
    let menu = match list {
        Some(_) => vec![
            (CardAction::Duplicate, Availability::Available),
            set_default(is_default),
        ],
        None => Vec::new(),
    };
    Card {
        id: None,
        name: ordo_black().name().to_owned(),
        damaged: false,
        statuses,
        usage: plans.map(usage),
        menu,
        open: list.map(|_| "View"),
        restore: false,
    }
}

/// The parish cards: readable Themes in the order they were made, then the
/// damaged ones. Archived ones are left out unless asked for.
pub(crate) fn parish(
    list: &ThemeList,
    show_archived: bool,
    degraded: impl Fn(ThemeId) -> bool,
    plans: impl Fn(ThemeId) -> Option<usize>,
) -> Vec<Card> {
    let readable = list.themes.iter().filter_map(|record| {
        let archived = record.archived_at.is_some();
        if archived && !show_archived {
            return None;
        }
        let id = record.theme.id();
        let is_default = record.is_parish_default;
        let statuses = [
            (is_default, Status::ParishDefault),
            (degraded(id), Status::Degraded),
            (archived, Status::Archived),
        ]
        .into_iter()
        .filter_map(|(shown, status)| shown.then_some(status))
        .collect();
        let menu = if archived {
            Vec::new()
        } else {
            vec![
                (CardAction::Rename, Availability::Available),
                (CardAction::Duplicate, Availability::Available),
                set_default(is_default),
                archive(is_default),
                (CardAction::History, Availability::Available),
            ]
        };
        Some(Card {
            id: Some(id),
            name: record.theme.name().to_owned(),
            damaged: false,
            statuses,
            usage: plans(id).map(usage),
            menu,
            open: (!archived).then_some(CardAction::Edit.label()),
            restore: archived,
        })
    });
    let damaged = list.damaged.iter().filter_map(|theme| {
        if theme.archived && !show_archived {
            return None;
        }
        let statuses = [
            (theme.is_parish_default, Status::ParishDefault),
            (theme.archived, Status::Archived),
        ]
        .into_iter()
        .filter_map(|(shown, status)| shown.then_some(status))
        .collect();
        let mut menu = Vec::new();
        if !theme.archived {
            menu.push(archive(theme.is_parish_default));
        }
        if theme.is_parish_default {
            menu.push((CardAction::SetOrdoBlack, Availability::Available));
        }
        if !theme.archived {
            menu.push((CardAction::History, Availability::Available));
        }
        Some(Card {
            id: Some(theme.id),
            name: DAMAGED.to_owned(),
            damaged: true,
            statuses,
            usage: None,
            menu,
            open: None,
            restore: theme.archived,
        })
    });
    readable.chain(damaged).collect()
}

/// How many Themes are archived, readable or not.
pub(crate) fn archived_count(list: &ThemeList) -> usize {
    let readable = list
        .themes
        .iter()
        .filter(|t| t.archived_at.is_some())
        .count();
    readable + list.damaged.iter().filter(|theme| theme.archived).count()
}
