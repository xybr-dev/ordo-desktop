//! Conditional inclusion rules and their evaluation (Decisions 75 and 287).

use std::collections::BTreeSet;
use std::fmt;

/// The kind of liturgical day a Celebration is.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum LiturgicalDay {
    /// A Sunday.
    Sunday,
    /// A Solemnity.
    Solemnity,
    /// A Feast.
    Feast,
    /// An ordinary weekday.
    Weekday,
}

/// A liturgical season.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Season {
    /// Advent.
    Advent,
    /// Christmas.
    Christmas,
    /// Ordinary Time.
    OrdinaryTime,
    /// Lent.
    Lent,
    /// Easter.
    Easter,
}

/// What is known about a Celebration. Either value may be missing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CelebrationContext {
    /// The kind of day.
    pub day: Option<LiturgicalDay>,
    /// The season.
    pub season: Option<Season>,
}

/// What a matching rule does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleMode {
    /// The item is included when the rule matches and omitted otherwise.
    IncludeOnlyOn,
    /// The item is omitted when the rule matches and included otherwise.
    OmitOn,
}

/// The one rule of a conditional item. It always names a day or a season.
///
/// The rule matches when the Celebration has any day or season it names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConditionalRule {
    mode: RuleMode,
    days: BTreeSet<LiturgicalDay>,
    seasons: BTreeSet<Season>,
}

impl ConditionalRule {
    /// A rule over at least one day or season.
    pub fn new(
        mode: RuleMode,
        days: impl IntoIterator<Item = LiturgicalDay>,
        seasons: impl IntoIterator<Item = Season>,
    ) -> Result<Self, EmptyRule> {
        let days: BTreeSet<_> = days.into_iter().collect();
        let seasons: BTreeSet<_> = seasons.into_iter().collect();
        if days.is_empty() && seasons.is_empty() {
            return Err(EmptyRule);
        }
        Ok(Self {
            mode,
            days,
            seasons,
        })
    }

    /// What a match does.
    pub fn mode(&self) -> RuleMode {
        self.mode
    }

    /// The days named; empty means the rule does not look at the day.
    pub fn days(&self) -> &BTreeSet<LiturgicalDay> {
        &self.days
    }

    /// The seasons named; empty means the rule does not look at the season.
    pub fn seasons(&self) -> &BTreeSet<Season> {
        &self.seasons
    }

    /// Whether [`Self::evaluate`] gives `result` for some Celebration,
    /// known or not in either dimension.
    ///
    /// Stored results are checked with this, so they depend on what a rule
    /// means. A change of meaning needs a new content version.
    pub(in crate::mass_planning) fn can_give(&self, result: Evaluation) -> bool {
        use LiturgicalDay::{Feast, Solemnity, Sunday, Weekday};
        use Season::{Advent, Christmas, Easter, Lent, OrdinaryTime};
        let days = [
            None,
            Some(Sunday),
            Some(Solemnity),
            Some(Feast),
            Some(Weekday),
        ];
        let seasons = [
            None,
            Some(Advent),
            Some(Christmas),
            Some(OrdinaryTime),
            Some(Lent),
            Some(Easter),
        ];
        days.into_iter().any(|day| {
            seasons
                .into_iter()
                .any(|season| self.evaluate(CelebrationContext { day, season }) == result)
        })
    }

    /// The automatic result for one Celebration.
    ///
    /// A missing value leaves the result unresolved, unless the other value
    /// already matches.
    pub fn evaluate(&self, context: CelebrationContext) -> Evaluation {
        // `None` is a named dimension whose value is unknown.
        let day = names(&self.days, context.day);
        let season = names(&self.seasons, context.season);
        let matched = match (day, season) {
            (Some(true), _) | (_, Some(true)) => true,
            (Some(false), Some(false)) => false,
            _ => {
                return Evaluation {
                    outcome: Outcome::Unresolved,
                    reason: Reason::Missing {
                        day: day.is_none(),
                        season: season.is_none(),
                    },
                };
            }
        };
        let outcome = if matched == (self.mode == RuleMode::IncludeOnlyOn) {
            Outcome::Included
        } else {
            Outcome::Omitted
        };
        let reason = if matched {
            Reason::Matched {
                day: context.day.filter(|_| day == Some(true)),
                season: context.season.filter(|_| season == Some(true)),
            }
        } else {
            Reason::NotMatched
        };
        Evaluation { outcome, reason }
    }
}

/// Whether the rule names this value. A dimension that names nothing never
/// does, whether or not the value is known.
fn names<T: Ord>(named: &BTreeSet<T>, value: Option<T>) -> Option<bool> {
    if named.is_empty() {
        return Some(false);
    }
    value.map(|value| named.contains(&value))
}

/// A rule that names no day and no season.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EmptyRule;

impl fmt::Display for EmptyRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a rule needs at least one day or season")
    }
}

impl std::error::Error for EmptyRule {}

/// Whether an item takes part in a Mass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// It does.
    Included,
    /// It does not, but stays visible.
    Omitted,
    /// Ordo cannot tell, and says so.
    Unresolved,
}

/// Why the automatic result is what it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    /// The item has no rule.
    Unconditional,
    /// The rule matched these values.
    Matched {
        /// The day, when the rule names it.
        day: Option<LiturgicalDay>,
        /// The season, when the rule names it.
        season: Option<Season>,
    },
    /// The rule did not match.
    NotMatched,
    /// The rule needs a value the Celebration does not have.
    Missing {
        /// The day is needed and unknown.
        day: bool,
        /// The season is needed and unknown.
        season: bool,
    },
}

/// The automatic result and its reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Evaluation {
    /// Whether the item takes part.
    pub outcome: Outcome,
    /// Why.
    pub reason: Reason,
}

/// The operator's decision for one Mass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Override {
    /// Include the item.
    Include,
    /// Omit the item.
    Omit,
}

/// The automatic result with the operator's override kept beside it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Inclusion {
    automatic: Evaluation,
    operator: Option<Override>,
}

impl Inclusion {
    /// An automatic result with no override.
    pub fn new(automatic: Evaluation) -> Self {
        Self {
            automatic,
            operator: None,
        }
    }

    /// The automatic result, unchanged by any override.
    pub fn automatic(&self) -> Evaluation {
        self.automatic
    }

    /// The override, if the operator made one.
    pub fn operator(&self) -> Option<Override> {
        self.operator
    }

    /// Sets or clears the override.
    pub fn set_override(&mut self, operator: Option<Override>) {
        self.operator = operator;
    }

    /// The override when there is one, else the automatic result.
    pub fn effective(&self) -> Outcome {
        match self.operator {
            Some(Override::Include) => Outcome::Included,
            Some(Override::Omit) => Outcome::Omitted,
            None => self.automatic.outcome,
        }
    }
}
