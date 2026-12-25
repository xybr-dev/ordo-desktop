//! What each group and row says and offers, decided apart from how it is
//! drawn. Which list a Celebration is in, and the order, are the domain's.

use std::collections::{BTreeMap, BTreeSet};

use domain::{
    civil::CivilDate,
    identity::{CelebrationId, ChoirId, MassPlanId},
    mass_planning::{
        CelebrationGroup, LiturgicalColor, MassGroups, MassPlan, MassPlanError, PlanRecord,
    },
    song_library::match_key,
};
use storage::DamagedMassPlan;
use ui::{primitives::Availability, tokens};

use super::store::Records;
use crate::masses::templates::cards::season_label;

pub(crate) const DAMAGED_CELEBRATION: &str = "Celebration that can\u{2019}t be read";
pub(crate) const DAMAGED_PLAN: &str = "Mass that can\u{2019}t be read";
/// The group of damaged plans that name no Celebration.
pub(crate) const OTHERS: &str = "Masses that can\u{2019}t be read";
pub(crate) const NO_CHOIR: &str = "No choir";
/// History groups past the latest ones start closed; this many stay open.
const OPEN_IN_HISTORY: usize = 4;

/// The list being shown.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Tab {
    Upcoming,
    History,
    Archive,
}

impl Tab {
    /// The tab a local view of Masses names, if it is one of these lists.
    pub(crate) fn of(view: &str) -> Option<Self> {
        match view {
            "Upcoming" => Some(Self::Upcoming),
            "History" => Some(Self::History),
            "Archive" => Some(Self::Archive),
            _ => None,
        }
    }
}

/// What a focusable row stands for.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Key {
    Celebration(CelebrationId),
    Plan(MassPlanId),
    /// The group of plans that name no Celebration.
    Others,
}

impl Key {
    pub(super) fn record(self) -> Option<PlanRecord> {
        match self {
            Self::Celebration(id) => Some(PlanRecord::Celebration(id)),
            Self::Plan(id) => Some(PlanRecord::Plan(id)),
            Self::Others => None,
        }
    }

    pub(super) fn of(record: PlanRecord) -> Self {
        match record {
            PlanRecord::Celebration(id) => Self::Celebration(id),
            PlanRecord::Plan(id) => Self::Plan(id),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RowAction {
    Archive,
    Restore,
    Delete,
}

pub(crate) type MenuEntry = (RowAction, &'static str, Availability);

/// One plan.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlanRow {
    pub key: Key,
    /// The scheduled start as `06:00`; empty for a damaged plan.
    pub time: String,
    /// The scheduled date and time; empty for a damaged plan.
    pub when: String,
    pub anticipated: bool,
    pub language: Option<&'static str>,
    pub choir: Option<String>,
    pub presider: Option<String>,
    /// `None` for a damaged plan.
    pub findings: Option<usize>,
    pub damaged: bool,
    /// It stays in Archive for as long as its Celebration is archived.
    pub held: bool,
    /// What a sentence calls it.
    pub name: String,
    pub actions: Vec<MenuEntry>,
}

impl PlanRow {
    /// Everything that tells this row from the others.
    pub(crate) fn accessible_name(&self) -> String {
        if self.damaged {
            return format!("{DAMAGED_PLAN}.");
        }
        let mut name = format!("{}.", self.when);
        if self.anticipated {
            name.push_str(" Anticipated.");
        }
        let parts = [
            self.language.unwrap_or_default(),
            self.choir.as_deref().unwrap_or(NO_CHOIR),
            self.presider.as_deref().unwrap_or("No presider"),
        ];
        for part in parts {
            name.push_str(&format!(" {part}."));
        }
        if let Some(findings) = self.findings {
            name.push_str(&format!(" {}.", needs_text(findings)));
        }
        name
    }
}

/// One Celebration with the plans listed under it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Group {
    pub key: Key,
    pub title: String,
    /// What a sentence calls it.
    pub name: String,
    /// The date, season and color name, those it has.
    pub facts: Vec<String>,
    pub color: Option<LiturgicalColor>,
    /// Plans listed under it, filtered out or not.
    pub count: usize,
    /// The findings of those plans together.
    pub needs: usize,
    pub damaged: bool,
    /// The plans that pass the filters.
    pub rows: Vec<PlanRow>,
    pub actions: Vec<MenuEntry>,
    pub open_by_default: bool,
}

impl Group {
    pub(crate) fn count_text(&self) -> String {
        match self.count {
            1 => "1 Mass".to_owned(),
            n => format!("{n} Masses"),
        }
    }

    /// Everything that tells this group from the others.
    pub(crate) fn accessible_name(&self) -> String {
        let mut name = format!("{}.", self.title);
        for fact in &self.facts {
            name.push_str(&format!(" {fact}."));
        }
        name.push_str(&format!(" {}.", self.count_text()));
        if self.count > 0 {
            name.push_str(&format!(" {}.", needs_text(self.needs)));
        }
        name
    }
}

/// What a plan or a group still needs, never said to be ready.
pub(crate) fn needs_text(findings: usize) -> String {
    match findings {
        0 => "Nothing flagged".to_owned(),
        1 => "1 thing to check".to_owned(),
        n => format!("{n} things to check"),
    }
}

/// The color's name, and its swatch where the design has one.
pub(crate) fn color(color: LiturgicalColor) -> (&'static str, Option<u32>) {
    use tokens::color as token;
    match color {
        LiturgicalColor::White => ("White", Some(token::LITURGICAL_WHITE)),
        LiturgicalColor::Red => ("Red", Some(token::LITURGICAL_RED)),
        LiturgicalColor::Green => ("Green", Some(token::LITURGICAL_GREEN)),
        LiturgicalColor::Violet => ("Violet", Some(token::LITURGICAL_PURPLE)),
        LiturgicalColor::Rose => ("Rose", Some(token::LITURGICAL_ROSE)),
        LiturgicalColor::Black => ("Black", None),
        LiturgicalColor::Gold => ("Gold", None),
    }
}

/// The date as a list shows it, with its year when `year` is asked for.
fn day(date: CivilDate, year: bool) -> String {
    let named = time::Month::try_from(date.month()).ok().and_then(|month| {
        let day = time::Date::from_calendar_date(date.year().into(), month, date.day()).ok()?;
        let (weekday, month) = (day.weekday().to_string(), month.to_string());
        let (weekday, month) = (weekday.get(..3)?, month.get(..3)?);
        let text = format!("{weekday} {} {month}", date.day());
        Some(match year {
            true => format!("{text} {}", date.year()),
            false => text,
        })
    });
    named.unwrap_or_else(|| date.to_string())
}

/// What narrows the lists. Archive is narrowed by the query alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Filters {
    pub query: String,
    pub language: Option<&'static str>,
    /// `Some(None)` is the plans with no Choir.
    pub choir: Option<Option<ChoirId>>,
}

impl Filters {
    pub(crate) fn is_set(&self) -> bool {
        !self.query.trim().is_empty() || self.language.is_some() || self.choir.is_some()
    }
}

/// The names of the Choirs, by identity.
pub(super) type Choirs = BTreeMap<ChoirId, String>;

fn choir_name(choirs: &Choirs, id: ChoirId) -> String {
    let name = choirs.get(&id).cloned();
    name.unwrap_or_else(|| "Unknown choir".to_owned())
}

/// Whether nothing at all is recorded.
pub(super) fn is_empty(records: &Records) -> bool {
    let list = &records.list;
    list.celebrations.celebrations.is_empty()
        && list.celebrations.damaged.is_empty()
        && list.plans.plans.is_empty()
        && list.plans.damaged.is_empty()
}

/// The languages and Choirs of the plans in Upcoming and History, the latter
/// by name, with `None` last for the plans that have none.
pub(super) fn choices(
    records: &Records,
    today: CivilDate,
    choirs: &Choirs,
) -> (Vec<&'static str>, Vec<(Option<ChoirId>, String)>) {
    let grouped = records.plans.grouped(today);
    let listed = grouped.upcoming.iter().chain(&grouped.history);
    let plans = listed
        .flat_map(|group| &group.plans)
        .filter_map(|id| records.plans.plan(*id).ok());
    let mut languages = BTreeSet::new();
    let mut named = BTreeMap::new();
    let mut unassigned = false;
    for plan in plans {
        languages.insert(plan.language());
        match plan.details().choir {
            Some(id) => {
                let name = choir_name(choirs, id);
                named.insert((match_key(&name), id), (Some(id), name));
            }
            None => unassigned = true,
        }
    }
    let mut named: Vec<_> = named.into_values().collect();
    if unassigned {
        named.push((None, NO_CHOIR.to_owned()));
    }
    (languages.into_iter().collect(), named)
}

/// Where a damaged plan shows.
#[derive(Clone, Copy)]
struct Placed<'a> {
    plan: &'a DamagedMassPlan,
    tab: Tab,
    /// `None` when its Celebration cannot be found.
    under: Option<CelebrationId>,
    held: bool,
}

/// A damaged plan goes where the domain put its Celebration, unless it is
/// archived.
fn placed<'a>(records: &'a Records, grouped: &MassGroups) -> Vec<Placed<'a>> {
    let damaged = &records.list.plans.damaged;
    damaged
        .iter()
        .map(|plan| {
            let readable = plan
                .celebration
                .and_then(|id| records.plans.celebration(id).ok());
            let unread = records.list.celebrations.damaged.iter();
            let unread = unread
                .filter(|record| Some(record.id) == plan.celebration)
                .map(|record| record.archived)
                .next();
            let held = readable
                .map(|celebration| celebration.archive_state().is_archived())
                .or(unread);
            let under = held.and(plan.celebration);
            let held = held.unwrap_or(false);
            let past = |group: &CelebrationGroup| Some(group.celebration) == under;
            let tab = if plan.archived || held {
                Tab::Archive
            } else if grouped.history.iter().any(past) {
                Tab::History
            } else {
                Tab::Upcoming
            };
            Placed {
                plan,
                tab,
                under,
                held,
            }
        })
        .collect()
}

/// Why a Celebration cannot be deleted yet, if it can't.
fn deletion(records: &Records, id: CelebrationId) -> Availability {
    // The domain refuses while it has a readable plan; storage also counts the
    // damaged ones, and those of a damaged Celebration.
    let refused = records.plans.clone().delete_celebration(id);
    let damaged = records.list.plans.damaged.iter();
    let has_plans = matches!(refused, Err(MassPlanError::CelebrationHasPlans(_)))
        || damaged.into_iter().any(|plan| plan.celebration == Some(id));
    match has_plans {
        true => Availability::unavailable("Delete its Masses first"),
        false => Availability::Available,
    }
}

/// A Celebration's menu. **Add Mass**, **Edit details** and **Reuse for
/// another Celebration** are added here.
fn celebration_actions(
    records: &Records,
    tab: Tab,
    id: CelebrationId,
    archived: bool,
) -> Vec<MenuEntry> {
    if tab != Tab::Archive {
        vec![(RowAction::Archive, "Archive", Availability::Available)]
    } else if archived {
        vec![
            (RowAction::Restore, "Restore", Availability::Available),
            (RowAction::Delete, DELETE, deletion(records, id)),
        ]
    } else {
        // Listed only for its archived plans.
        Vec::new()
    }
}

const DELETE: &str = "Delete permanently\u{2026}";

/// A plan's menu. **Open**, **Reuse** and **Duplicate** are added here.
fn plan_actions(tab: Tab, own_archived: bool) -> Vec<MenuEntry> {
    let entry = |action, label| (action, label, Availability::Available);
    match tab {
        Tab::Archive if own_archived => vec![
            entry(RowAction::Restore, "Restore"),
            entry(RowAction::Delete, DELETE),
        ],
        // Archived through its Celebration, so only that can be restored.
        Tab::Archive => vec![entry(RowAction::Delete, DELETE)],
        _ => vec![entry(RowAction::Archive, "Archive")],
    }
}

fn plan_row(
    records: &Records,
    tab: Tab,
    plan: &MassPlan,
    title: &str,
    held: bool,
    choirs: &Choirs,
) -> PlanRow {
    let schedule = plan.schedule();
    let time = schedule.time.to_string();
    let details = plan.details();
    let findings = records.plans.findings(plan.id()).map(|found| found.len());
    PlanRow {
        key: Key::Plan(plan.id()),
        when: format!("{} \u{b7} {time}", day(schedule.date, false)),
        name: format!("the {time} Mass of {title}"),
        time,
        anticipated: schedule.anticipated,
        language: Some(plan.language()),
        choir: details.choir.map(|id| choir_name(choirs, id)),
        presider: details.presider.clone(),
        findings: findings.ok(),
        damaged: false,
        held,
        actions: plan_actions(tab, plan.archive_state().is_archived()),
    }
}

fn damaged_row(tab: Tab, placed: Placed<'_>) -> PlanRow {
    PlanRow {
        key: Key::Plan(placed.plan.id),
        time: String::new(),
        when: String::new(),
        anticipated: false,
        language: None,
        choir: None,
        presider: None,
        findings: None,
        damaged: true,
        held: placed.held,
        name: format!("a {DAMAGED_PLAN}"),
        actions: plan_actions(tab, placed.plan.archived),
    }
}

/// Whether the plan passes the two filters. A damaged one has neither value.
fn passes(records: &Records, row: &PlanRow, filters: &Filters) -> bool {
    let Key::Plan(id) = row.key else { return true };
    let plan = records.plans.plan(id).ok();
    let language = filters
        .language
        .is_none_or(|language| row.language == Some(language));
    let choir = filters
        .choir
        .is_none_or(|choir| plan.is_some_and(|plan| plan.details().choir == choir));
    language && choir
}

/// Whether the query is in the title, or in the Choir, Presider or location of
/// one of the plans.
fn found(records: &Records, group: &Group, query: &str) -> bool {
    let query = match_key(query);
    let holds = |text: &str| match_key(text).contains(&query);
    query.is_empty()
        || holds(&group.title)
        || group.rows.iter().any(|row| {
            let Key::Plan(id) = row.key else {
                return false;
            };
            let location = records.plans.plan(id).ok();
            let location = location.and_then(|plan| plan.details().location.as_deref());
            let fields = [row.choir.as_deref(), row.presider.as_deref(), location];
            fields.into_iter().flatten().any(holds)
        })
}

/// The group of a readable Celebration, with its readable plans in the
/// domain's order and then the damaged ones.
fn readable_group(
    records: &Records,
    tab: Tab,
    id: CelebrationId,
    plans: &[MassPlanId],
    damaged: &[Placed<'_>],
    choirs: &Choirs,
) -> Option<Group> {
    let celebration = records.plans.celebration(id).ok()?;
    let details = celebration.details();
    let archived = celebration.archive_state().is_archived();
    let mut rows: Vec<PlanRow> = plans
        .iter()
        .filter_map(|plan| records.plans.plan(*plan).ok())
        .map(|plan| plan_row(records, tab, plan, &details.title, archived, choirs))
        .collect();
    let needs = rows.iter().filter_map(|row| row.findings).sum();
    let unread = damaged.iter().filter(|placed| placed.under == Some(id));
    rows.extend(unread.map(|placed| damaged_row(tab, *placed)));
    let mut facts = vec![day(details.date, true)];
    facts.extend(details.season.map(|season| season_label(season).to_owned()));
    facts.extend(details.color.map(|named| color(named).0.to_owned()));
    Some(Group {
        key: Key::Celebration(id),
        title: details.title.clone(),
        name: details.title.clone(),
        facts,
        color: details.color,
        count: rows.len(),
        needs,
        damaged: false,
        rows,
        actions: celebration_actions(records, tab, id, archived),
        open_by_default: true,
    })
}

/// The groups of damaged records: each damaged Celebration, then the plans
/// that have none.
fn damaged_groups(records: &Records, tab: Tab, damaged: &[Placed<'_>]) -> Vec<Group> {
    let group = |key, title: &str, name: String, rows: Vec<PlanRow>, actions| Group {
        key,
        title: title.to_owned(),
        name,
        facts: Vec::new(),
        color: None,
        count: rows.len(),
        needs: 0,
        damaged: true,
        rows,
        actions,
        open_by_default: true,
    };
    let rows_under = |under| -> Vec<PlanRow> {
        let placed = damaged.iter().filter(|placed| placed.under == under);
        placed.map(|placed| damaged_row(tab, *placed)).collect()
    };
    let mut groups = Vec::new();
    for record in &records.list.celebrations.damaged {
        let rows = rows_under(Some(record.id));
        let own = if record.archived {
            Tab::Archive
        } else {
            Tab::Upcoming
        };
        if own != tab && rows.is_empty() {
            continue;
        }
        let actions = if own == tab {
            celebration_actions(records, tab, record.id, record.archived)
        } else {
            Vec::new()
        };
        let name = format!("the {DAMAGED_CELEBRATION}");
        let key = Key::Celebration(record.id);
        groups.push(group(key, DAMAGED_CELEBRATION, name, rows, actions));
    }
    let rows = rows_under(None);
    if !rows.is_empty() {
        groups.push(group(
            Key::Others,
            OTHERS,
            OTHERS.to_owned(),
            rows,
            Vec::new(),
        ));
    }
    groups
}

/// The groups of one list, in order, narrowed by `filters`. A query leaves
/// out the groups it is nowhere in; a filter leaves a group with no rows.
pub(super) fn groups(
    records: &Records,
    tab: Tab,
    today: CivilDate,
    filters: &Filters,
    choirs: &Choirs,
) -> Vec<Group> {
    let grouped = records.plans.grouped(today);
    let damaged: Vec<Placed<'_>> = placed(records, &grouped)
        .into_iter()
        .filter(|placed| placed.tab == tab)
        .collect();
    let listed = match tab {
        Tab::Upcoming => &grouped.upcoming,
        Tab::History => &grouped.history,
        Tab::Archive => &grouped.archive,
    };
    let mut groups: Vec<Group> = listed
        .iter()
        .filter_map(|group| {
            let (id, plans) = (group.celebration, &group.plans);
            readable_group(records, tab, id, plans, &damaged, choirs)
        })
        .collect();
    // A Celebration in Archive for a damaged plan alone is not the domain's.
    for placed in &damaged {
        let Some(id) = placed.under else { continue };
        if groups.iter().all(|group| group.key != Key::Celebration(id)) {
            groups.extend(readable_group(records, tab, id, &[], &damaged, choirs));
        }
    }
    if tab == Tab::History {
        for group in groups.iter_mut().skip(OPEN_IN_HISTORY) {
            group.open_by_default = false;
        }
    }
    groups.extend(damaged_groups(records, tab, &damaged));
    groups.retain(|group| found(records, group, &filters.query));
    if tab != Tab::Archive {
        for group in &mut groups {
            group.rows.retain(|row| passes(records, row, filters));
        }
    }
    groups
}
