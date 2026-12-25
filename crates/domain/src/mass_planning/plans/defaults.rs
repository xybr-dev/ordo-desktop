//! The Parish's Regular Presiders and the values new plans start with
//! (Decision 89), and the names suggested for Presider and location.

use std::cmp::Reverse;
use std::fmt;

use crate::mass_planning::plans::library::MassPlans;
use crate::mass_planning::plans::model::ParishDefaults;

/// Why a change to the defaults was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MassDefaultsError {
    /// A name is blank.
    BlankName,
    /// The name is already listed, ignoring case.
    DuplicateName,
    /// No Regular Presider has that position.
    UnknownPresider,
}

impl fmt::Display for MassDefaultsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BlankName => "a name is blank",
            Self::DuplicateName => "the name is already listed",
            Self::UnknownPresider => "no Regular Presider is at that position",
        })
    }
}

impl std::error::Error for MassDefaultsError {}

/// The Regular Presiders in the operator's order, at most one of them the
/// default, and the Default Mass location.
///
/// Names are trimmed and not blank, and no presider is listed twice, ignoring
/// case.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MassDefaults {
    presiders: Vec<String>,
    /// A position in `presiders`.
    default: Option<usize>,
    location: Option<String>,
}

impl MassDefaults {
    /// The Regular Presiders, in order.
    pub fn presiders(&self) -> &[String] {
        &self.presiders
    }

    /// The Default Presider.
    pub fn default_presider(&self) -> Option<&str> {
        let at = self.default?;
        self.presiders.get(at).map(String::as_str)
    }

    /// The Default Mass location.
    pub fn location(&self) -> Option<&str> {
        self.location.as_deref()
    }

    /// Lists `name` last.
    pub fn add_presider(&mut self, name: &str) -> Result<(), MassDefaultsError> {
        let name = named(name)?;
        let key = name.to_lowercase();
        if self.presiders.iter().any(|each| each.to_lowercase() == key) {
            return Err(MassDefaultsError::DuplicateName);
        }
        self.presiders.push(name);
        Ok(())
    }

    /// Gives the presider at `at` another name. It keeps its place, and stays
    /// the default if it was.
    pub fn rename_presider(&mut self, at: usize, name: &str) -> Result<(), MassDefaultsError> {
        self.check_position(at)?;
        let name = named(name)?;
        let key = name.to_lowercase();
        let mut others = self.presiders.iter().enumerate().filter(|(i, _)| *i != at);
        if others.any(|(_, each)| each.to_lowercase() == key) {
            return Err(MassDefaultsError::DuplicateName);
        }
        self.presiders[at] = name;
        Ok(())
    }

    /// Takes the presider at `at` off the list. Removing the default leaves
    /// none.
    pub fn remove_presider(&mut self, at: usize) -> Result<(), MassDefaultsError> {
        self.check_position(at)?;
        self.presiders.remove(at);
        self.default = self
            .default
            .filter(|default| *default != at)
            .map(|default| default - usize::from(default > at));
        Ok(())
    }

    /// Moves the presider at `from` so that it is at `to`.
    pub fn move_presider(&mut self, from: usize, to: usize) -> Result<(), MassDefaultsError> {
        self.check_position(from)?;
        self.check_position(to)?;
        let chosen = self.default_presider().map(str::to_owned);
        let name = self.presiders.remove(from);
        self.presiders.insert(to, name);
        self.default =
            chosen.and_then(|chosen| self.presiders.iter().position(|each| *each == chosen));
        Ok(())
    }

    /// Makes the presider at `at` the default, or has none.
    pub fn choose_default(&mut self, at: Option<usize>) -> Result<(), MassDefaultsError> {
        if let Some(at) = at {
            self.check_position(at)?;
        }
        self.default = at;
        Ok(())
    }

    /// Sets the Default Mass location, or has none.
    pub fn set_location(&mut self, location: Option<&str>) -> Result<(), MassDefaultsError> {
        self.location = location.map(named).transpose()?;
        Ok(())
    }

    /// What a new plan starts with.
    pub fn for_new_plans(&self) -> ParishDefaults {
        ParishDefaults {
            presider: self.default_presider().map(str::to_owned),
            location: self.location.clone(),
        }
    }

    fn check_position(&self, at: usize) -> Result<(), MassDefaultsError> {
        match at < self.presiders.len() {
            true => Ok(()),
            false => Err(MassDefaultsError::UnknownPresider),
        }
    }
}

fn named(name: &str) -> Result<String, MassDefaultsError> {
    let name = name.trim();
    match name.is_empty() {
        true => Err(MassDefaultsError::BlankName),
        false => Ok(name.to_owned()),
    }
}

/// The names offered for a plan's Presider and location, best first.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SuggestedNames {
    /// The Regular Presiders in order, then others used in plans.
    pub presiders: Vec<String>,
    /// The Default Mass location, then others used in plans.
    pub locations: Vec<String>,
}

impl MassPlans {
    /// The parish's names, then those of the plans from the latest scheduled
    /// Mass back. No name is offered twice, ignoring case.
    pub fn suggested_names(&self, defaults: &MassDefaults) -> SuggestedNames {
        let mut plans: Vec<_> = self.plans.values().collect();
        plans.sort_by_key(|plan| Reverse((plan.schedule.date, plan.schedule.time, plan.id)));
        let presiders = plans
            .iter()
            .filter_map(|plan| plan.details.presider.as_ref());
        let locations = plans
            .iter()
            .filter_map(|plan| plan.details.location.as_ref());
        SuggestedNames {
            presiders: once_each(defaults.presiders.iter().chain(presiders)),
            locations: once_each(defaults.location.iter().chain(locations)),
        }
    }
}

fn once_each<'a>(names: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    names
        .map(|name| name.trim())
        .filter(|name| seen.insert(name.to_lowercase()))
        .map(str::to_owned)
        .collect()
}
