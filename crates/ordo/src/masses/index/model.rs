//! What each group and row says and offers, decided apart from how it is
//! drawn. Which list a Celebration is in, and the order, are the domain's.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use domain::{
    civil::CivilDate,
    identity::{CelebrationId, ChoirId, MassPlanId},
    mass_planning::{CelebrationGroup, LiturgicalColor, MassGroups, MassPlan, PlanRecord},
    song_library::{SongLibrary, match_key},
};
use storage::DamagedMassPlan;
use ui::{
    primitives::{Availability, record::StatusTone},
    tokens,
};

use super::{standing::Standing, store::Records};
pub(super) use crate::masses::templates::cards::season_label as season;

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
    /// The local view of Masses that shows it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Upcoming => "Upcoming",
            Self::History => "History",
            Self::Archive => "Archive",
        }
    }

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
    /// Of a plan.
    Open,
    /// Of a Celebration.
    AddMass,
    /// Of a Celebration.
    EditDetails,
    /// Of a Celebration's plans, or of one plan, for another Celebration.
    Reuse,
    /// Of a plan.
    Duplicate,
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
    pub standing: Option<Standing>,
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
        let mut name = format!("{}.", capitalized(&self.name));
        if self.damaged {
            return name;
        }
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
        if let Some(standing) = self.standing {
            name.push_str(&format!(" {}.", standing.words()));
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
    /// How ready each readable one is, filtered out or not.
    pub standings: Vec<Standing>,
    /// How many of those plans are damaged.
    pub unread: usize,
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

    /// What the header says is left, each with the tone of its marker; none
    /// for nothing to flag.
    pub(crate) fn roll_up(&self) -> Vec<(String, Option<StatusTone>)> {
        let marked = |text: &str, tone| (text.to_owned(), Some(tone));
        if self.damaged {
            return vec![marked("Can\u{2019}t be read", StatusTone::Danger)];
        }
        if self.count == 0 {
            return vec![marked("No Mass plans", StatusTone::Danger)];
        }
        let mut said = Vec::new();
        if self.unread > 0 {
            let unread = format!("{} can\u{2019}t be read", self.unread);
            said.push((unread, Some(StatusTone::Danger)));
        }
        said.extend(self.tally());
        said
    }

    /// How many of its plans are ready, of all it lists. While any is being
    /// checked no number of ready ones is claimed.
    fn tally(&self) -> Vec<(String, Option<StatusTone>)> {
        let of = |wanted: fn(&Standing) -> bool| {
            self.standings.iter().filter(|each| wanted(each)).count()
        };
        // Damaged plans alone are said already.
        if self.standings.is_empty() {
            return Vec::new();
        }
        let incomplete = of(|each| matches!(each, Standing::Incomplete { .. }));
        let mut said = Vec::new();
        if of(|each| matches!(each, Standing::Checking { .. })) > 0 {
            if incomplete > 0 {
                let text = format!("{incomplete} incomplete");
                said.push((text, Some(StatusTone::Danger)));
            }
            said.push(("Checking readiness".to_owned(), None));
            return said;
        }
        let ready = of(|each| *each == Standing::Ready);
        let all = self.count;
        said.push(match ready == all {
            true if all == 1 => ("1 of 1 ready".to_owned(), Some(StatusTone::Live)),
            true => (format!("All {all} ready"), Some(StatusTone::Live)),
            false => {
                let unchecked = of(|each| *each == Standing::Unreadable);
                let tone = match incomplete > 0 || unchecked > 0 || self.unread > 0 {
                    true => StatusTone::Danger,
                    false => StatusTone::Warning,
                };
                (format!("{ready} of {all} ready"), Some(tone))
            }
        });
        said
    }

    /// Everything that tells this group from the others.
    pub(crate) fn accessible_name(&self) -> String {
        let mut name = format!("{}.", capitalized(&self.name));
        // The name already says the date.
        for fact in self.facts.iter().skip(1) {
            name.push_str(&format!(" {fact}."));
        }
        name.push_str(&format!(" {}.", self.count_text()));
        if self.count > 0 || self.damaged {
            for (said, _) in self.roll_up() {
                name.push_str(&format!(" {said}."));
            }
        }
        name
    }
}

pub(super) fn capitalized(text: &str) -> String {
    let mut rest = text.chars();
    let first = rest.next().into_iter().flat_map(char::to_uppercase);
    first.collect::<String>() + rest.as_str()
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
pub(in crate::masses) fn day(date: CivilDate, year: bool) -> String {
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
    /// `Some(true)` for **Ready**, `Some(false)` for **Needs work**.
    pub ready: Option<bool>,
}

impl Filters {
    pub(crate) fn is_set(&self) -> bool {
        !self.query.trim().is_empty()
            || self.language.is_some()
            || self.choir.is_some()
            || self.ready.is_some()
    }
}

/// The names of the Choirs, by identity.
pub(super) type Choirs = BTreeMap<ChoirId, String>;

/// The names of the Choirs in `library`, archived ones too.
pub(super) fn choirs(library: &SongLibrary) -> Choirs {
    let choirs = library.choirs();
    choirs
        .map(|choir| (choir.id(), choir.name().to_owned()))
        .collect()
}

pub(super) fn choir_name(choirs: &Choirs, id: ChoirId) -> String {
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

/// Adds `part` to the names still alike, where it tells some of them apart.
fn tell_apart(names: &mut [(Key, String)], part: impl Fn(Key) -> String) {
    let mut alike: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (key, name) in names.iter() {
        alike.entry(match_key(name)).or_default().insert(part(*key));
    }
    for (key, name) in names.iter_mut() {
        if alike
            .get(&match_key(name))
            .is_some_and(|parts| parts.len() > 1)
        {
            name.push_str(", ");
            name.push_str(&part(*key));
        }
    }
}

/// Adds "(2 of 3)" to the names still alike, in the order given.
fn numbered(names: &mut [(Key, String)]) {
    let mut totals: HashMap<String, usize> = HashMap::new();
    for (_, name) in names.iter() {
        *totals.entry(match_key(name)).or_default() += 1;
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (_, name) in names.iter_mut() {
        let alike = match_key(name);
        let total = totals.get(&alike).copied().unwrap_or(1);
        if total > 1 {
            let at = seen.entry(alike).or_default();
            *at += 1;
            name.push_str(&format!(" ({at} of {total})"));
        }
    }
}

/// What sentences call each record, each told from every other one: its title
/// and date, and for a plan its time, then its language and Choir if needed.
fn names(records: &Records, choirs: &Choirs) -> HashMap<Key, String> {
    let mut celebrations: Vec<(Key, String)> = records
        .plans
        .celebrations()
        .map(|celebration| {
            let details = celebration.details();
            let name = format!("{} on {}", details.title, day(details.date, true));
            (Key::Celebration(celebration.id()), name)
        })
        .collect();
    let damaged = records.list.celebrations.damaged.iter();
    celebrations.extend(damaged.map(|record| {
        let name = format!("the {DAMAGED_CELEBRATION}");
        (Key::Celebration(record.id), name)
    }));
    numbered(&mut celebrations);
    let mut names: HashMap<Key, String> = celebrations.into_iter().collect();

    let mut plans: Vec<(Key, String)> = records
        .plans
        .plans()
        .map(|plan| {
            let schedule = plan.schedule();
            let celebration = records.plans.celebration(plan.celebration()).ok();
            let title = celebration.map_or("", |celebration| &celebration.details().title);
            let (time, date) = (schedule.time, day(schedule.date, true));
            let name = format!("the {time} Mass of {title} on {date}");
            (Key::Plan(plan.id()), name)
        })
        .collect();
    let plan = |key| match key {
        Key::Plan(id) => records.plans.plan(id).ok(),
        _ => None,
    };
    tell_apart(&mut plans, |key| {
        plan(key).map_or(String::new(), |plan| plan.language().to_owned())
    });
    tell_apart(&mut plans, |key| {
        let choir = plan(key).and_then(|plan| plan.details().choir);
        choir.map_or(NO_CHOIR.to_owned(), |id| choir_name(choirs, id))
    });
    plans.extend(records.list.plans.damaged.iter().map(|plan| {
        let of = plan.celebration.map(Key::Celebration);
        let name = match of.and_then(|of| names.get(&of)) {
            Some(of) => format!("a {DAMAGED_PLAN}, of {of}"),
            None => format!("a {DAMAGED_PLAN}"),
        };
        (Key::Plan(plan.id), name)
    }));
    numbered(&mut plans);
    names.extend(plans);
    names
}

/// What the lists read from the records, worked out once until the records,
/// the date or a Choir's name change.
pub(super) struct Listing {
    today: CivilDate,
    choirs: Choirs,
    grouped: MassGroups,
    names: HashMap<Key, String>,
}

impl Listing {
    pub(super) fn name(&self, key: Key) -> String {
        self.names.get(&key).cloned().unwrap_or_default()
    }

    /// The readable plans listed on `tab`, filtered out or not.
    pub(super) fn plans(&self, tab: Tab) -> impl Iterator<Item = MassPlanId> {
        let listed = match tab {
            Tab::Upcoming => &self.grouped.upcoming,
            Tab::History => &self.grouped.history,
            Tab::Archive => &self.grouped.archive,
        };
        listed.iter().flat_map(|group| group.plans.iter().copied())
    }
}

pub(super) fn listing(records: &Records, today: CivilDate, choirs: Choirs) -> Rc<Listing> {
    let last = records.listed.borrow().clone();
    if let Some(last) = last.filter(|last| last.today == today && last.choirs == choirs) {
        return last;
    }
    let listed = Rc::new(Listing {
        today,
        grouped: records.plans.grouped(today),
        names: names(records, &choirs),
        choirs,
    });
    *records.listed.borrow_mut() = Some(listed.clone());
    listed
}

/// The languages and Choirs of the plans in Upcoming and History, the latter
/// by name, with `None` last for the plans that have none.
pub(super) fn choices(
    records: &Records,
    listing: &Listing,
) -> (Vec<&'static str>, Vec<(Option<ChoirId>, String)>) {
    let grouped = &listing.grouped;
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
                let name = choir_name(&listing.choirs, id);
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

/// Why a Celebration cannot be deleted yet, if it can't: storage refuses
/// while it has a plan, damaged ones included.
fn deletion(records: &Records, id: CelebrationId) -> Availability {
    let damaged = records.list.plans.damaged.iter();
    let has_plans = records.plans.plans_of(id).next().is_some()
        || damaged.into_iter().any(|plan| plan.celebration == Some(id));
    match has_plans {
        true => Availability::unavailable("Delete its Masses first"),
        false => Availability::Available,
    }
}

/// A Celebration's menu, apart from what only a readable one offers.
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

/// A plan's menu. Only a plan that can be read is `copyable`.
fn plan_actions(tab: Tab, own_archived: bool, copyable: bool) -> Vec<MenuEntry> {
    let entry = |action, label| (action, label, Availability::Available);
    let mut actions = vec![entry(RowAction::Open, "Open")];
    if copyable && tab != Tab::Archive {
        actions.extend([
            entry(RowAction::Reuse, "Reuse"),
            entry(RowAction::Duplicate, "Duplicate"),
        ]);
    }
    match tab {
        Tab::Archive if own_archived => actions.extend([
            entry(RowAction::Restore, "Restore"),
            entry(RowAction::Delete, DELETE),
        ]),
        // Archived through its Celebration, so only that can be restored.
        Tab::Archive => actions.push(entry(RowAction::Delete, DELETE)),
        _ => actions.push(entry(RowAction::Archive, "Archive")),
    }
    actions
}

/// How ready a plan is, as far as it is known now.
pub(super) type Standings<'a> = &'a dyn Fn(MassPlanId) -> Standing;

fn plan_row(
    listing: &Listing,
    standing: Standings<'_>,
    tab: Tab,
    plan: &MassPlan,
    held: bool,
) -> PlanRow {
    let schedule = plan.schedule();
    let time = schedule.time.to_string();
    let details = plan.details();
    PlanRow {
        key: Key::Plan(plan.id()),
        when: format!("{} \u{b7} {time}", day(schedule.date, false)),
        name: listing.name(Key::Plan(plan.id())),
        time,
        anticipated: schedule.anticipated,
        language: Some(plan.language()),
        choir: details.choir.map(|id| choir_name(&listing.choirs, id)),
        presider: details.presider.clone(),
        // History shows when a Mass was presented instead (Decision 285).
        standing: (tab != Tab::History).then(|| standing(plan.id())),
        damaged: false,
        held,
        actions: plan_actions(tab, plan.archive_state().is_archived(), true),
    }
}

fn damaged_row(listing: &Listing, tab: Tab, placed: Placed<'_>) -> PlanRow {
    PlanRow {
        key: Key::Plan(placed.plan.id),
        time: String::new(),
        when: String::new(),
        anticipated: false,
        language: None,
        choir: None,
        presider: None,
        standing: None,
        damaged: true,
        held: placed.held,
        name: listing.name(Key::Plan(placed.plan.id)),
        actions: plan_actions(tab, placed.plan.archived, false),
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
    // A damaged one is known not to be ready.
    let ready = filters.ready.is_none_or(|ready| {
        row.standing
            .map_or(!ready, |standing| standing.passes(ready))
    });
    language && choir && ready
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
    listing: &Listing,
    standing: Standings<'_>,
    tab: Tab,
    id: CelebrationId,
    plans: &[MassPlanId],
    damaged: &[Placed<'_>],
) -> Option<Group> {
    let celebration = records.plans.celebration(id).ok()?;
    let details = celebration.details();
    let archived = celebration.archive_state().is_archived();
    let mut rows: Vec<PlanRow> = plans
        .iter()
        .filter_map(|plan| records.plans.plan(*plan).ok())
        .map(|plan| plan_row(listing, standing, tab, plan, archived))
        .collect();
    let standings = rows.iter().filter_map(|row| row.standing).collect();
    let unread = damaged.iter().filter(|placed| placed.under == Some(id));
    rows.extend(unread.map(|placed| damaged_row(listing, tab, *placed)));
    let mut facts = vec![day(details.date, true)];
    facts.extend(details.season.map(|season| self::season(season).to_owned()));
    facts.extend(details.color.map(|named| color(named).0.to_owned()));
    let mut actions = celebration_actions(records, tab, id, archived);
    if tab != Tab::Archive {
        let entry = |action, label| (action, label, Availability::Available);
        let mut changes = vec![
            entry(RowAction::AddMass, "Add Mass"),
            entry(RowAction::EditDetails, "Edit details"),
        ];
        let mut own = records.plans.plans_of(id);
        if own.any(|plan| !plan.archive_state().is_archived()) {
            changes.push(entry(RowAction::Reuse, "Reuse for another Celebration"));
        }
        actions.splice(0..0, changes);
    }
    Some(Group {
        key: Key::Celebration(id),
        title: details.title.clone(),
        name: listing.name(Key::Celebration(id)),
        facts,
        color: details.color,
        count: rows.len(),
        standings,
        unread: rows.iter().filter(|row| row.damaged).count(),
        damaged: false,
        rows,
        actions,
        open_by_default: true,
    })
}

/// The groups of damaged records: each damaged Celebration, then the plans
/// that have none.
fn damaged_groups(
    records: &Records,
    listing: &Listing,
    tab: Tab,
    damaged: &[Placed<'_>],
) -> Vec<Group> {
    let group = |key, title: &str, name: String, rows: Vec<PlanRow>, actions| Group {
        key,
        title: title.to_owned(),
        name,
        facts: Vec::new(),
        color: None,
        count: rows.len(),
        standings: Vec::new(),
        unread: rows.len(),
        damaged: true,
        rows,
        actions,
        open_by_default: true,
    };
    let rows_under = |under| -> Vec<PlanRow> {
        let placed = damaged.iter().filter(|placed| placed.under == under);
        placed
            .map(|placed| damaged_row(listing, tab, *placed))
            .collect()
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
        let key = Key::Celebration(record.id);
        let name = listing.name(key);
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
    listing: &Listing,
    standing: Standings<'_>,
    tab: Tab,
    filters: &Filters,
) -> Vec<Group> {
    let grouped = &listing.grouped;
    let damaged: Vec<Placed<'_>> = placed(records, grouped)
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
            readable_group(records, listing, standing, tab, id, plans, &damaged)
        })
        .collect();
    // A Celebration in Archive for a damaged plan alone is not the domain's.
    for placed in &damaged {
        let Some(id) = placed.under else { continue };
        if groups.iter().all(|group| group.key != Key::Celebration(id)) {
            let group = readable_group(records, listing, standing, tab, id, &[], &damaged);
            groups.extend(group);
        }
    }
    if tab == Tab::History {
        for group in groups.iter_mut().skip(OPEN_IN_HISTORY) {
            group.open_by_default = false;
        }
    }
    groups.extend(damaged_groups(records, listing, tab, &damaged));
    groups.retain(|group| found(records, group, &filters.query));
    if tab != Tab::Archive {
        for group in &mut groups {
            group.rows.retain(|row| passes(records, row, filters));
        }
    }
    groups
}
