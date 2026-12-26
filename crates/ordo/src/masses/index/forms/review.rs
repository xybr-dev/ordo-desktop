//! What a change to a Celebration does to its Masses, in words, before it is
//! saved (Decision 82). The facts are the domain's review; readiness is the
//! readiness store's.

use std::collections::BTreeMap;

use domain::{
    civil::CivilDate,
    identity::MassPlanId,
    mass_planning::{
        CelebrationDetails, CelebrationReview, MassPlan, MassReview, RuleChange, SharedField,
    },
};
use gpui::{
    AnyElement, FontWeight, IntoElement as _, ParentElement as _, SharedString, div, prelude::*,
};
use ui::environment::UiEnvironment;

use super::{
    super::{
        model::{self, Key, Listing},
        standing::{Standing, warnings},
        store::{Records, refused_plan},
    },
    Before, group, hint,
};
use crate::masses::{
    details::MassDetails, item_editors::rule_why, planner::items::outcome_word, readiness::Compared,
};

const AGAIN: &str = "Something was changed since you started. This is your change over what is \
    saved now.";

const INTO_HISTORY: &str = "It moves to History as a past Mass. It can\u{2019}t be edited there until you \
    choose Edit past plan.";
const OUT_OF_HISTORY: &str =
    "It moves back to Upcoming, where it can be edited. It is no longer past.";

/// One Mass the change does something to.
struct Mass {
    plan: MassPlanId,
    name: String,
    lines: Vec<String>,
}

/// A review and what it says.
pub(super) struct Reviewed {
    pub review: CelebrationReview,
    /// The Masses in use that can't be read, so nothing is known of them.
    unread: usize,
    /// What was saved meanwhile is under the change now.
    again: bool,
    fields: Vec<String>,
    masses: Vec<Mass>,
    /// What readiness says of a Mass, before and after.
    readiness: BTreeMap<MassPlanId, String>,
}

impl Reviewed {
    /// The review of saving `details` over `before` on `today`.
    pub(super) fn new(
        records: &Records,
        listing: Option<&Listing>,
        before: &Before,
        details: CelebrationDetails,
        today: CivilDate,
    ) -> Result<Self, SharedString> {
        let review = records.plans.review_celebration(before.id, details, today);
        let review = review.map_err(refused_plan)?;
        let was = MassDetails::shared_lines(&before.details);
        let will = MassDetails::shared_lines(&review.details);
        let fields = was.into_iter().zip(will);
        let fields = fields
            .filter(|(was, will)| was != will)
            .map(|((name, was), (_, will))| format!("{name}: from {was} to {will}"))
            .collect();
        let masses = review
            .affected()
            .filter_map(|mass| {
                let plan = records.plans.plan(mass.plan).ok()?;
                let name = listing.map(|listing| listing.name(Key::Plan(mass.plan)));
                Some(Mass {
                    plan: mass.plan,
                    name: model::capitalized(&name.unwrap_or_default()),
                    lines: lines(mass, plan),
                })
            })
            .collect();
        let damaged = records.list.plans.damaged.iter();
        let damaged = damaged.filter(|plan| plan.celebration == Some(before.id) && !plan.archived);
        Ok(Self {
            unread: damaged.count(),
            again: false,
            fields,
            masses,
            readiness: BTreeMap::new(),
            review,
        })
    }

    /// The same, made over what was saved meanwhile.
    pub(super) fn made_again(self) -> Self {
        Self {
            again: true,
            ..self
        }
    }

    /// Whether the operator has to see it before it is saved.
    pub(super) fn asks(&self) -> bool {
        self.again || self.unread > 0 || !self.masses.is_empty()
    }

    /// The Masses whose readiness it tells: a past one has none to tell.
    pub(super) fn plans(&self) -> Vec<MassPlanId> {
        let told = self.review.affected().filter(|mass| !mass.past_after);
        told.map(|mass| mass.plan).collect()
    }

    /// How many Masses it is about.
    pub(super) fn summary(&self) -> String {
        let changed = match self.masses.len() {
            0 => "No Mass changes.",
            1 => "1 Mass is affected. What is written and chosen in it stays.",
            n => {
                return format!(
                    "{n} Masses are affected. What is written and chosen in them stays."
                );
            }
        };
        changed.to_owned()
    }

    pub(super) fn set_readiness(&mut self, known: Vec<Compared>) {
        let known = known.into_iter();
        self.readiness = known.map(|known| (known.plan, readiness(&known))).collect();
    }

    pub(super) fn render(&self, environment: UiEnvironment) -> AnyElement {
        let line = |text: &str| {
            let selector = format!("review-{text}");
            hint(text.to_owned(), environment).debug_selector(move || selector)
        };
        let masses = self.masses.iter().map(|mass| {
            let readiness = self.readiness.get(&mass.plan);
            group(environment)
                .debug_selector(|| "review-mass".into())
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(mass.name.clone()),
                )
                .children(mass.lines.iter().map(|text| line(text)))
                .children(readiness.map(|text| line(text)))
        });
        let unread = match self.unread {
            0 => None,
            1 => Some(
                "1 Mass can\u{2019}t be read, so Ordo can\u{2019}t say what changes for it."
                    .to_owned(),
            ),
            n => Some(format!(
                "{n} Masses can\u{2019}t be read, so Ordo can\u{2019}t say what changes for them."
            )),
        };
        let about = group(environment)
            .children(self.again.then(|| line(AGAIN)))
            .children(self.fields.iter().map(|text| line(text)));
        group(environment)
            .debug_selector(|| "celebration-review".into())
            .child(about)
            .children(masses)
            .children(unread.map(|text| line(&text)))
            .into_any_element()
    }
}

fn lines(mass: &MassReview, plan: &MassPlan) -> Vec<String> {
    let mut said = Vec::new();
    let past = match (mass.past_before, mass.past_after) {
        (true, true) => Some("This Mass is past."),
        (false, true) => Some(INTO_HISTORY),
        (true, false) => Some(OUT_OF_HISTORY),
        (false, false) => None,
    };
    said.extend(past.map(str::to_owned));
    let day = model::day(plan.schedule().date, true);
    match (mass.misfit_before, mass.misfit_after) {
        (before, Some(why)) if before != Some(why) => said.push(format!(
            "Its date, {day}, would not fit: {why}. The Mass isn\u{2019}t moved."
        )),
        (Some(_), None) => said.push(format!("Its date, {day}, would fit the Celebration again.")),
        _ => {}
    }
    let shown = match mass.title_cue[..] {
        [] => None,
        [SharedField::Date] => Some("date"),
        [SharedField::Title] => Some("title"),
        _ => Some("date and title"),
    };
    said.extend(shown.map(|shown| format!("Its title Slide shows the new {shown}.")));
    said.extend(mass.rules.iter().map(|rule| {
        let item = plan.sections().item(rule.item);
        let title = item.map_or("Mass item", |item| item.title().for_operator());
        format!("{title}: {}", ruled(rule))
    }));
    said
}

/// What the rule says and would say, and what the item keeps.
fn ruled(rule: &RuleChange) -> String {
    let (before, after) = (rule.before, rule.after);
    let kept = outcome_word(rule.held.effective());
    let stays = match (rule.held.operator(), after.outcome == rule.held.effective()) {
        (Some(_), true) => format!("It stays {kept}, as chosen by hand."),
        (Some(_), false) => format!("It stays {kept}, because that was chosen by hand."),
        (None, true) => format!("It is {kept} already."),
        (None, false) => format!("It stays {kept} until you change it on the Mass."),
    };
    format!(
        "the rule says {}, because {}. It would say {}, because {}. {stays}",
        outcome_word(before.outcome),
        rule_why(before),
        outcome_word(after.outcome),
        rule_why(after),
    )
}

/// What readiness says before and after. A Slide with new words is checked only
/// once they are saved, and nothing stays that isn't known.
fn readiness(known: &Compared) -> String {
    let after = Standing::of(Some(&known.after), false);
    let then = match (after, known.after.is_open()) {
        (Standing::Checking { review: 0 }, _) => "checked again once this is saved".to_owned(),
        (Standing::Checking { review }, _) => {
            format!("{}, and checked again once this is saved", warnings(review))
        }
        (after, true) => format!("{}, and checked again once this is saved", after.words()),
        (after, false) => after.words(),
    };
    let Some(before) = &known.before else {
        return format!("Readiness then: {then}.");
    };
    let open = before.is_open() && !known.gave_up;
    let before = Standing::of(Some(before), known.gave_up);
    if !open && !known.after.is_open() && before == after {
        return format!("Readiness stays: {}.", before.words());
    }
    let was = match before {
        Standing::Checking { review: 0 } => "still being checked".to_owned(),
        Standing::Checking { review } => format!("{} so far", warnings(review)),
        before if open => format!("{} so far", before.words()),
        before => before.words(),
    };
    format!("Readiness: {was}, then {then}.")
}
