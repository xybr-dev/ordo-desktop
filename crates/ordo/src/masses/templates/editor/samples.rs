//! The sample Celebrations a template's rules can be tried on, and how their
//! results read. The results are the domain's own evaluation.

use domain::mass_planning::{
    CelebrationContext, ConditionalRule, LiturgicalDay, Outcome, Reason, Requirement, Season,
    TemplateItem,
};

use crate::{
    mass_structure::Mark,
    masses::templates::cards::{day_label, season_label},
};

/// A made-up Celebration: its name and what is known of it.
pub(super) struct Sample {
    pub name: &'static str,
    pub context: CelebrationContext,
}

const fn sample(name: &'static str, day: LiturgicalDay, season: Option<Season>) -> Sample {
    Sample {
        name,
        context: CelebrationContext {
            day: Some(day),
            season,
        },
    }
}

pub(super) const SAMPLES: [Sample; 6] = [
    sample(
        "Ika-32 nga Domingo \u{b7} Sun 8 Nov",
        LiturgicalDay::Sunday,
        Some(Season::OrdinaryTime),
    ),
    sample(
        "Unang Domingo sa Adviento \u{b7} Sun 29 Nov",
        LiturgicalDay::Sunday,
        Some(Season::Advent),
    ),
    sample(
        "Ikatulong Domingo sa Kwaresma \u{b7} Sun 28 Feb",
        LiturgicalDay::Sunday,
        Some(Season::Lent),
    ),
    sample(
        "All Saints \u{b7} Sun 1 Nov",
        LiturgicalDay::Solemnity,
        Some(Season::OrdinaryTime),
    ),
    sample(
        "Tuesday of week 31 \u{b7} Tue 3 Nov",
        LiturgicalDay::Weekday,
        Some(Season::OrdinaryTime),
    ),
    sample(
        "A Celebration with no season set",
        LiturgicalDay::Sunday,
        None,
    ),
];

pub(super) const DAYS: [LiturgicalDay; 4] = [
    LiturgicalDay::Sunday,
    LiturgicalDay::Solemnity,
    LiturgicalDay::Feast,
    LiturgicalDay::Weekday,
];
pub(super) const SEASONS: [Season; 5] = [
    Season::Advent,
    Season::Christmas,
    Season::OrdinaryTime,
    Season::Lent,
    Season::Easter,
];

/// The days, then the seasons, a rule names.
fn named(rule: &ConditionalRule) -> Vec<&'static str> {
    let days = rule.days().iter().copied().map(day_label);
    days.chain(rule.seasons().iter().copied().map(season_label))
        .collect()
}

/// The result of `rule` for `context` and its reason, in words.
pub(super) fn result_text(rule: &ConditionalRule, context: CelebrationContext) -> String {
    let evaluation = rule.evaluate(context);
    let outcome = match evaluation.outcome {
        Outcome::Included => "Included",
        Outcome::Omitted => "Omitted",
        Outcome::Unresolved => "Unresolved",
    };
    match evaluation.reason {
        Reason::Matched { day, season } => {
            let day = day.map(day_label);
            let matched = day.into_iter().chain(season.map(season_label));
            format!("{outcome}: {}", matched.collect::<Vec<_>>().join(", "))
        }
        // The Celebration's own day or season, whichever the rule asked
        // about, so a Solemnity on a Sunday doesn't read as a mistake.
        Reason::NotMatched if evaluation.outcome == Outcome::Omitted => {
            let day = context.day.filter(|_| !rule.days().is_empty());
            let season = context.season.filter(|_| !rule.seasons().is_empty());
            let own = day.map(day_label).into_iter();
            let own: Vec<_> = own.chain(season.map(season_label)).collect();
            format!(
                "{outcome}: {}, not {}",
                own.join(", "),
                named(rule).join(" or ")
            )
        }
        Reason::Missing { day, season } => {
            let missing = match (day, season) {
                (true, true) => "day or season",
                (true, false) => "day",
                _ => "season",
            };
            format!("{outcome} \u{b7} The Celebration has no {missing}")
        }
        Reason::NotMatched | Reason::Unconditional => outcome.to_owned(),
    }
}

/// How the outline marks an item while it is checked against `sample`: only
/// what its rule would omit, or cannot tell.
pub(super) fn mark(item: &TemplateItem, sample: &Sample) -> Option<Mark> {
    let Requirement::Conditional(rule) = item.requirement() else {
        return None;
    };
    let outcome = rule.evaluate(sample.context).outcome;
    (outcome != Outcome::Included).then(|| Mark {
        reason: result_text(rule, sample.context).into(),
        omitted: outcome == Outcome::Omitted,
    })
}
