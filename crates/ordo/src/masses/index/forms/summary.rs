//! What a copy keeps, leaves to finish and leaves behind, in words, from the
//! domain's own answer. Shown before the step and again after it.

use domain::{
    identity::MassItemId,
    mass_planning::{
        Derivation, MassPlan, NotCopied, Outcome, PlanItem, Requirement, ReuseSummary,
    },
};
use gpui::{Div, FontWeight, ParentElement as _, Styled as _, div, px};
use ui::{environment::UiEnvironment, tokens};

use super::{group, hint};

/// Item names listed before the rest are only counted, so that one line stays
/// readable.
const NAMED: usize = 6;

/// The headings of the three lists before a step.
pub(super) const BEFORE: [&str; 3] = ["Kept", "Left to finish", "Not copied"];
/// The headings of the three lists after it.
pub(crate) const AFTER: [&str; 3] = ["Copied", "Needs review", "Stayed behind"];

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Summary {
    pub kept: Vec<String>,
    pub left: Vec<String>,
    pub stayed: Vec<String>,
}

fn name(item: &PlanItem) -> String {
    item.title().for_operator().to_owned()
}

/// The first names, and how many more there are.
fn listed(names: Vec<String>) -> String {
    let more = names.len().saturating_sub(NAMED);
    let mut said = names.into_iter().take(NAMED).collect::<Vec<_>>().join(", ");
    if more > 0 {
        said.push_str(&format!(" and {more} more"));
    }
    said
}

fn items(count: usize) -> String {
    match count {
        1 => "1 Mass item".to_owned(),
        n => format!("{n} Mass items in order"),
    }
}

fn seasonal(item: &PlanItem) -> bool {
    matches!(item.requirement(), Requirement::Conditional(rule) if !rule.seasons().is_empty())
}

/// What `plan` still has to be filled in or looked at.
fn unfinished(plan: &MassPlan) -> Vec<String> {
    let named = |wanted: fn(&PlanItem) -> bool| {
        let items = plan.items().filter(move |item| wanted(item));
        items.map(name).collect::<Vec<_>>()
    };
    [
        (
            "To fill",
            named(|item| {
                item.content().is_empty() && item.inclusion().effective() != Outcome::Omitted
            }),
        ),
        (
            "Marked Needs review, as readings and text written for one Mass",
            named(|item| item.needs_review() && !seasonal(item)),
        ),
        (
            "Marked Needs review, as seasonal items",
            named(|item| item.needs_review() && seasonal(item)),
        ),
    ]
    .into_iter()
    .filter(|(_, names)| !names.is_empty())
    .map(|(said, names)| format!("{said}: {}", listed(names)))
    .collect()
}

fn all_of_it(count: usize) -> Vec<String> {
    vec![
        format!("{}, with Songs and Arrangements", items(count)),
        "Responses, Cues, Theme choices and changes made for that Mass".to_owned(),
        "The language, Choir, Presider, Location and private notes".to_owned(),
    ]
}

/// A Duplicate in the same language; `copy` is the new plan.
pub(super) fn duplicated(copy: &MassPlan) -> Summary {
    Summary {
        kept: all_of_it(copy.items().count()),
        left: unfinished(copy),
        stayed: Vec::new(),
    }
}

/// A Reuse for another Celebration; `copy` is the new plan.
pub(super) fn reused(copy: &MassPlan, summary: &ReuseSummary) -> Summary {
    let mut stayed = vec!["The old Celebration, date and history".to_owned()];
    if summary.not_copied.contains(&NotCopied::TitleText) {
        stayed.push("The title Cue\u{2019}s own text".to_owned());
    }
    Summary {
        kept: all_of_it(summary.copied),
        left: unfinished(copy),
        stayed,
    }
}

/// A Duplicate into another language, from the template's structure.
pub(super) fn derived(source: &MassPlan, derivation: &Derivation, language: &str) -> Summary {
    let summary = derivation.summary();
    let new = |id: &MassItemId| {
        let mut items = derivation
            .sections()
            .sections()
            .iter()
            .flat_map(|section| section.items());
        items.find(|item| item.id() == *id).map(name)
    };
    let old = |id: MassItemId| source.items().find(|item| item.id() == id).map(name);
    let mut kept = vec![format!(
        "The structure, responses and Holds of the {language} template"
    )];
    if summary.kept_theme.is_some() {
        kept.push("The Mass Theme".to_owned());
    }
    let arranged = summary.kept_arrangements.iter();
    let arranged: Vec<String> = arranged.filter_map(|(id, _)| new(id)).collect();
    if !arranged.is_empty() {
        kept.push(format!("Arrangements for {}", listed(arranged)));
    }
    let unfinished: Vec<String> = summary.unfinished.iter().filter_map(new).collect();
    let left = (!unfinished.is_empty()).then(|| format!("To fill: {}", listed(unfinished)));

    let mut stayed = Vec::new();
    let (mut lost, mut changes, mut arrangements, mut readings) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for each in &summary.not_copied {
        match *each {
            NotCopied::Notes => stayed.push("The private notes".to_owned()),
            NotCopied::TitleTurnedOff => {
                stayed.push("That the title Cue was turned off".to_owned());
            }
            NotCopied::TitleText => stayed.push("The title Cue\u{2019}s own text".to_owned()),
            NotCopied::Overrides(id) => changes.extend(old(id)),
            NotCopied::Item(id) => lost.extend(old(id)),
            NotCopied::Arrangement { item, .. } => arrangements.extend(old(item)),
            NotCopied::Reading(id) => readings.extend(old(id)),
        }
    }
    for (said, names) in [
        ("No place for", lost),
        ("Changes made to", changes),
        ("Arrangements not sung in this language, for", arrangements),
        ("The text of", readings),
    ] {
        if !names.is_empty() {
            stayed.push(format!("{said} {}", listed(names)));
        }
    }
    Summary {
        kept,
        left: left.into_iter().collect(),
        stayed,
    }
}

/// The three lists under their headings; an empty one is left out.
pub(crate) fn render(
    summary: &Summary,
    headings: [&'static str; 3],
    environment: UiEnvironment,
) -> Div {
    let scale = environment.preferences().scale;
    let lists = [&summary.kept, &summary.left, &summary.stayed];
    let drawn = headings
        .into_iter()
        .zip(lists)
        .filter(|(_, lines)| !lines.is_empty())
        .map(|(heading, lines)| {
            let lines = lines.iter().map(|line| hint(line.clone(), environment));
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(scale.apply(tokens::typography::META.size)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(heading),
                )
                .children(lines)
        });
    group(environment).children(drawn)
}
