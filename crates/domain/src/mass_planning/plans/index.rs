//! What Upcoming, History and Archive list, and in what order (Decisions 37,
//! 83 and 85).

use crate::civil::{CivilDate, CivilTime};
use crate::identity::{CelebrationId, MassPlanId};
use crate::mass_planning::celebrations::Celebration;
use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::model::MassPlan;
use crate::song_library::match_key;

/// One Celebration as a list shows it, with the plans listed under it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CelebrationGroup {
    /// The Celebration.
    pub celebration: CelebrationId,
    /// Its plans in this list, by date, time and identity.
    pub plans: Vec<MassPlanId>,
}

/// The groups of the three lists, each in order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MassGroups {
    /// Celebrations dated today or later, soonest first.
    pub upcoming: Vec<CelebrationGroup>,
    /// Celebrations dated before today, latest first.
    pub history: Vec<CelebrationGroup>,
    /// Archived Celebrations with all their plans, and the archived plans of
    /// the others, latest first.
    pub archive: Vec<CelebrationGroup>,
}

/// What orders one group: its start, liturgical date, title and identity.
type Key = (
    (CivilDate, Option<CivilTime>),
    CivilDate,
    String,
    CelebrationId,
);

impl MassPlans {
    /// Sorts the library into Upcoming, History and Archive as seen on
    /// `today`, the local date.
    pub fn grouped(&self, today: CivilDate) -> MassGroups {
        let mut upcoming = Vec::new();
        let mut history = Vec::new();
        let mut archive = Vec::new();
        for celebration in self.celebrations() {
            let (archived, active): (Vec<&MassPlan>, Vec<&MassPlan>) =
                self.plans_of(celebration.id()).partition(|plan| {
                    celebration.archive_state().is_archived() || plan.archive_state().is_archived()
                });
            if celebration.archive_state().is_archived() {
                archive.push(ordered(celebration, archived));
                continue;
            }
            if !archived.is_empty() {
                archive.push(ordered(celebration, archived));
            }
            if celebration.details().date < today {
                history.push(ordered(celebration, active));
            } else {
                upcoming.push(ordered(celebration, active));
            }
        }
        MassGroups {
            upcoming: sorted(upcoming, false),
            history: sorted(history, true),
            archive: sorted(archive, true),
        }
    }
}

/// The group of `plans` under `celebration`, and what orders it.
fn ordered(celebration: &Celebration, mut plans: Vec<&MassPlan>) -> (Key, CelebrationGroup) {
    plans.sort_by_key(|plan| (plan.schedule().date, plan.schedule().time, plan.id()));
    let details = celebration.details();
    // No time is the start of the day, before any plan on it.
    let start = plans.first().map_or((details.date, None), |plan| {
        (plan.schedule().date, Some(plan.schedule().time))
    });
    let key = (
        start,
        details.date,
        match_key(&details.title),
        celebration.id(),
    );
    let group = CelebrationGroup {
        celebration: celebration.id(),
        plans: plans.iter().map(|plan| plan.id()).collect(),
    };
    (key, group)
}

fn sorted(mut groups: Vec<(Key, CelebrationGroup)>, backwards: bool) -> Vec<CelebrationGroup> {
    groups.sort_by(|(a, _), (b, _)| a.cmp(b));
    if backwards {
        groups.reverse();
    }
    groups.into_iter().map(|(_, group)| group).collect()
}
