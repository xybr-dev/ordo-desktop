//! The centre pane: the item chosen in the outline, whether a new plan needs
//! it and, for a conditional one, its rule with what the rule gives.

use std::collections::BTreeSet;

use domain::{
    identity::MassItemId,
    mass_planning::{
        ConditionalRule, LiturgicalDay, ReadingRole, Requirement, RuleMode, Season, TemplateItem,
        TemplateItemKind,
    },
    mass_sections::DEFAULT_LABELS,
    song_library::match_key,
};
use gpui::{AnyElement, Context, Div, ParentElement, Styled, Window, div, prelude::*, rgb};
use ui::{
    primitives::{
        Availability,
        selection::{Choice, Select, SelectionState},
        unavailable_cue,
    },
    tokens,
};

use super::{
    TemplateEditor, describe,
    fields::Text,
    panes::{TextRow, toggled},
    samples::{DAYS, SAMPLES, SEASONS, result_text},
};
use crate::{
    masses::{
        shared::ROLES,
        templates::cards::{day_label, season_label},
    },
    songs::arrangement_details::{chip, chip_row},
    three_panes::{Look, PaneOwner, Side},
};

/// The parts of the Mass a Song is usually for, as the mockup lists them. Any
/// other moment the Song Library's Songs name is offered after these.
pub(super) const MOMENTS: [&str; 9] = [
    "Entrance",
    "Penitential Act",
    "Gloria",
    "Preparation of the Gifts",
    "Sanctus",
    "Lord's Prayer",
    "Agnus Dei",
    "Communion",
    "Recessional",
];

/// The usual moment of a Song slot in a section that still has its default
/// name. The other sections have none of their own.
pub(super) fn usual_moment(section: &str) -> Option<&'static str> {
    let [_, opening, _, eucharist, closing, _] = DEFAULT_LABELS;
    let usual = [
        (opening, "Entrance"),
        (eucharist, "Preparation of the Gifts"),
        (closing, "Recessional"),
    ];
    let wanted = match_key(section);
    let found = usual
        .into_iter()
        .find(|(name, _)| match_key(name) == wanted);
    found.map(|(_, moment)| moment)
}

const NEEDS_ONE: &str = "A rule needs at least one day or season";

/// The requirements the domain lets this item have. Choosing Conditional
/// brings back `built`, the rule it had before, or else starts on Sunday, since
/// a rule must name something.
fn requirements(
    item: &TemplateItem,
    built: Option<&ConditionalRule>,
) -> Vec<(&'static str, Requirement)> {
    let rule = built.cloned().or_else(|| {
        ConditionalRule::new(RuleMode::IncludeOnlyOn, [LiturgicalDay::Sunday], []).ok()
    });
    let fixed = [
        ("Required", Requirement::Required),
        ("Optional", Requirement::Optional),
        ("Always", Requirement::Always),
    ];
    let conditional = rule.map(|rule| ("Conditional", Requirement::Conditional(rule)));
    fixed
        .into_iter()
        .chain(conditional)
        .filter(|(_, requirement)| {
            let kind = item.kind().clone();
            TemplateItem::new(item.id(), item.title(), requirement.clone(), kind).is_ok()
        })
        .collect()
}

fn hint(requirement: &Requirement) -> &'static str {
    match requirement {
        Requirement::Required => "Readiness reports it until it\u{2019}s filled.",
        Requirement::Optional => {
            "Left empty without a warning; removing it from a plan is one click."
        }
        Requirement::Always => "It is in every plan made from this template.",
        Requirement::Conditional(_) => "Included or omitted by the rule below.",
    }
}

impl TemplateEditor {
    pub(super) fn item_pane(
        &mut self,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let outline = self.outline.read(cx);
        let (selected, target) = (outline.selected(), outline.target());
        let sections = &self.draft.session.read(cx).content().sections;
        let found = selected.and_then(|id| {
            sections.sections().iter().find_map(|section| {
                let item = section.items().iter().find(|item| item.id() == id)?;
                Some((section.label().to_owned(), item.clone()))
            })
        });
        let Some((section, item)) = found else {
            let target = target.and_then(|id| sections.section(id));
            let section = target.map(|section| section.label().to_owned());
            return self.section_chosen(section.unwrap_or_default(), look);
        };
        let id = item.id();
        let heading = format!("{} \u{b7} {section}", describe(&item).kind);
        let name = TextRow {
            which: Text::Title(id),
            selector: "item-name",
            label: "Name in the outline",
            placeholder: "",
        };
        let name = self.text_row(name, look, window, cx);
        let requirement = self.requirement(&item, look, cx);
        let mut pane = look
            .column()
            .child(look.meta(heading))
            .child(name)
            .child(requirement);
        if let Requirement::Conditional(rule) = item.requirement() {
            pane = pane.child(self.rule(id, rule, look, cx));
        }
        match item.kind() {
            TemplateItemKind::SongSlot { moment } => {
                let chooser = self.moment(id, moment, look, window, cx);
                pane.child(chooser).child(slot(
                    "Song chosen in each plan",
                    "The template holds the place, not the Song.",
                    look,
                ))
            }
            TemplateItemKind::ReadingSlot { role, exchanges } => {
                let held = !exchanges.is_empty();
                let chooser = self.role(id, *role, held, look, window, cx);
                pane.child(chooser).child(slot(
                    "Text chosen in each plan",
                    "Readings change with every Celebration.",
                    look,
                ))
            }
            TemplateItemKind::Song { .. }
            | TemplateItemKind::ResponsePrayer { .. }
            | TemplateItemKind::GeneralPresentation { .. } => pane.child(
                slot(
                    "Linked to a Library entry",
                    "What it links to can\u{2019}t be changed yet.",
                    look,
                )
                .debug_selector(|| "item-linked".into()),
            ),
            TemplateItemKind::Hold => {
                let said = "Program is black until the operator moves on. Nothing is projected.";
                pane.child(
                    look.meta(said)
                        .debug_selector(move || format!("item-hold-{said}")),
                )
            }
        }
    }

    /// What the pane says while a section is selected and no item is.
    fn section_chosen(&self, section: String, look: Look) -> Div {
        let open = self
            .hidden()
            .any(|side| side == Side::Outline)
            .then(|| look.meta("Open Outline to see the items and add to them."));
        let selector = format!("item-section-{section}");
        look.column()
            .debug_selector(|| "item-none".into())
            .child(
                div()
                    .debug_selector(move || selector)
                    .child(look.strong(section)),
            )
            .child(look.meta("Add puts a new item at the end of this section."))
            .children(open)
    }

    fn requirement(
        &mut self,
        item: &TemplateItem,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = item.id();
        let held = std::mem::discriminant(item.requirement());
        if let Requirement::Conditional(rule) = item.requirement() {
            self.rules.insert(id, rule.clone());
        }
        let offered = requirements(item, self.rules.get(&id));
        let chips = offered.into_iter().map(|(label, requirement)| {
            let on = std::mem::discriminant(&requirement) == held;
            let editor = cx.weak_entity();
            let selector = format!("item-need-{label}");
            let button = chip(
                gpui::SharedString::from(selector.clone()),
                label.to_owned(),
                on,
                look.environment,
                move |_, cx| {
                    let requirement = requirement.clone();
                    let _ = editor.update(cx, |editor, cx| {
                        // The one in force keeps its rule.
                        if !on {
                            editor.set_item(id, |held, _| *held = requirement, cx);
                        }
                    });
                },
            );
            div().debug_selector(move || selector).child(button)
        });
        let content = look
            .stack()
            .child(look.label("In a new plan"))
            .child(chip_row(look.environment).children(chips))
            .child(look.meta(hint(item.requirement())));
        self.part("item-need", look, content, cx)
    }

    /// One chip of a rule, which makes it `next`. Without a `next` the last
    /// day or season stays.
    #[allow(clippy::too_many_arguments)]
    fn rule_chip(
        &self,
        id: MassItemId,
        selector: String,
        label: &'static str,
        on: bool,
        next: Option<ConditionalRule>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Div {
        let editor = cx.weak_entity();
        let held = next.is_none();
        let button = chip(
            gpui::SharedString::from(selector.clone()),
            label.to_owned(),
            on,
            look.environment,
            move |_, cx| {
                if let Some(rule) = next.clone() {
                    let _ = editor.update(cx, |editor, cx| {
                        let rule = Requirement::Conditional(rule);
                        editor.set_item(id, |held, _| *held = rule, cx);
                    });
                }
            },
        );
        // The reason stands under the whole row, so the chip keeps its width.
        let button = match held {
            true => button
                .availability(Availability::unavailable(NEEDS_ONE))
                .cue_hidden(),
            false => button,
        };
        div().debug_selector(move || selector).child(button)
    }

    fn rule(
        &mut self,
        id: MassItemId,
        rule: &ConditionalRule,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Div {
        let (mode, days, seasons) = (rule.mode(), rule.days(), rule.seasons());
        let remade = |mode, days: BTreeSet<LiturgicalDay>, seasons: BTreeSet<Season>| {
            ConditionalRule::new(mode, days, seasons).ok()
        };
        let modes = [
            ("Include only on", RuleMode::IncludeOnlyOn),
            ("Omit on", RuleMode::OmitOn),
        ]
        .map(|(label, choice)| {
            let next = remade(choice, days.clone(), seasons.clone());
            let selector = format!("rule-mode-{label}");
            self.rule_chip(id, selector, label, mode == choice, next, look, cx)
        });
        let day_chips = DAYS.map(|day| {
            let next = remade(mode, toggled(days, day), seasons.clone());
            let label = day_label(day);
            let selector = format!("rule-day-{label}");
            self.rule_chip(id, selector, label, days.contains(&day), next, look, cx)
        });
        let season_chips = SEASONS.map(|season| {
            let next = remade(mode, days.clone(), toggled(seasons, season));
            let label = season_label(season);
            let selector = format!("rule-season-{label}");
            self.rule_chip(
                id,
                selector,
                label,
                seasons.contains(&season),
                next,
                look,
                cx,
            )
        });
        let row = |chips: Vec<Div>| chip_row(look.environment).children(chips);
        let mode_part = look
            .stack()
            .child(look.label("Rule"))
            .child(row(modes.into()));
        // The one ticked day or season stays, and says why under its row.
        let cue = |held: bool| held.then(|| unavailable_cue(NEEDS_ONE, look.environment));
        let day_part = look
            .stack()
            .child(look.meta("Days"))
            .child(row(day_chips.into()))
            .children(cue(days.len() == 1 && seasons.is_empty()));
        let season_part = look
            .stack()
            .child(look.meta("Seasons"))
            .child(row(season_chips.into()))
            .children(cue(seasons.len() == 1 && days.is_empty()));
        let named: Vec<_> = days
            .iter()
            .copied()
            .map(day_label)
            .chain(seasons.iter().copied().map(season_label))
            .collect();
        let verb = match mode {
            RuleMode::IncludeOnlyOn => "Include only on",
            RuleMode::OmitOn => "Omit on",
        };
        let sentence = format!(
            "{verb} {}. In a plan the result shows with its reason and can be overridden for \
             that Mass. If a Celebration lacks the season or day this rule needs, the item stays \
             unresolved and Readiness warns.",
            named.join(", ")
        );
        let results = SAMPLES.iter().enumerate().map(|(at, sample)| {
            let result = result_text(rule, sample.context);
            let said = result.clone();
            div()
                .debug_selector(move || format!("rule-result-{at}-{said}"))
                .flex()
                .flex_wrap()
                .justify_between()
                .gap(look.size(tokens::spacing::RELATED))
                .py(look.size(tokens::spacing::RELATED_TIGHT))
                .border_b(gpui::px(tokens::border::SEPARATOR))
                .border_color(rgb(look.palette.border))
                .child(sample.name)
                .child(look.meta(result))
        });
        look.column()
            .child(self.part("item-rule-mode", look, mode_part, cx))
            .child(self.part("item-rule-days", look, day_part, cx))
            .child(self.part("item-rule-seasons", look, season_part, cx))
            .child(look.meta(sentence))
            .child(div().flex().flex_col().children(results))
    }

    fn moment(
        &mut self,
        id: MassItemId,
        moment: &str,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut names: Vec<String> = MOMENTS.map(str::to_owned).into();
        let mut keys: Vec<String> = names.iter().map(|name| match_key(name)).collect();
        let store = self.store.upgrade();
        let named = store.map_or_else(Vec::new, |store| store.read(cx).song_moments(cx));
        for name in named.into_iter().chain([moment.to_owned()]) {
            let key = match_key(&name);
            if !keys.contains(&key) {
                names.push(name);
                keys.push(key);
            }
        }
        let wanted = match_key(moment);
        let at = keys.iter().position(|key| *key == wanted);
        let unchosen = self.unchosen.borrow().contains(&id);
        let state = self.moment_choice.clone();
        choose(&state, &names, at, window, cx);
        let editor = cx.weak_entity();
        let select = Select::new("item-moment", "Usual moment", &state, look.environment)
            .on_surface(look.surface())
            .value_only()
            .on_select(move |chosen, _, cx| {
                if let Some(chosen) = chosen.and_then(|at| names.get(at).cloned()) {
                    let _ = editor.update(cx, |editor, cx| {
                        editor.unchosen.borrow_mut().remove(&id);
                        cx.notify();
                        let choose = |_: &mut Requirement, kind: &mut TemplateItemKind| {
                            if let TemplateItemKind::SongSlot { moment, .. } = kind {
                                *moment = chosen;
                            }
                        };
                        editor.set_item(id, choose, cx);
                    });
                }
            });
        let content = look
            .stack()
            .child(look.label("Usual moment"))
            .child(
                div().flex().child(
                    div()
                        .debug_selector(|| "item-moment-select".into())
                        .child(select),
                ),
            )
            .children(unchosen.then(|| {
                look.meta("Ordo started with the first one. Choose the moment this slot is for.")
                    .debug_selector(|| "item-moment-unchosen".into())
            }))
            .child(look.meta(
                "Filters the Song chooser in each plan to this moment and the plan\u{2019}s \
                 choir. Ordo never picks a Song by itself.",
            ));
        self.part("item-moment", look, content, cx)
    }

    /// `held` is whether the slot has exchanges.
    fn role(
        &mut self,
        id: MassItemId,
        role: ReadingRole,
        held: bool,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let names = ROLES.map(|(_, name)| name.to_owned());
        let at = ROLES.iter().position(|(held, _)| *held == role);
        let state = self.role_choice.clone();
        choose(&state, &names, at, window, cx);
        let editor = cx.weak_entity();
        let select = Select::new("item-role", "Reading role", &state, look.environment)
            .on_surface(look.surface())
            .value_only()
            .on_select(move |chosen, _, cx| {
                if let Some(&(chosen, _)) = chosen.and_then(|at| ROLES.get(at)) {
                    let _ = editor.update(cx, |editor, cx| {
                        let choose = |_: &mut Requirement, kind: &mut TemplateItemKind| {
                            // The slot's other fields stay as they are.
                            if let TemplateItemKind::ReadingSlot { role, .. } = kind {
                                *role = chosen;
                            }
                        };
                        editor.set_item(id, choose, cx);
                    });
                }
            });
        let content = look
            .stack()
            .child(look.label("Reading role"))
            .child(
                div().flex().child(
                    div()
                        .debug_selector(|| "item-role-select".into())
                        .child(select),
                ),
            )
            .child(look.meta("Each plan\u{2019}s readings fill this role."))
            .children(held.then(|| {
                look.meta(
                    "This slot has opening or closing exchanges, so it can\u{2019}t be the \
                     Responsorial Psalm, which has none.",
                )
                .debug_selector(|| "item-role-no-psalm".into())
            }));
        self.part("item-role", look, content, cx)
    }

    /// Gives an item another requirement or kind.
    fn set_item(
        &mut self,
        id: MassItemId,
        apply: impl FnOnce(&mut Requirement, &mut TemplateItemKind),
        cx: &mut Context<Self>,
    ) {
        self.change(
            |content| {
                let Some(item) = content.sections.item(id) else {
                    return;
                };
                let mut requirement = item.requirement().clone();
                let mut kind = item.kind().clone();
                apply(&mut requirement, &mut kind);
                if let Ok(item) = TemplateItem::new(id, item.title(), requirement, kind) {
                    // The item was just read from these sections.
                    let _ = content.sections.replace_item(item);
                }
            },
            cx,
        );
    }
}

/// Brings a chooser into line with what is stored.
pub(super) fn choose(
    state: &SelectionState,
    names: &[String],
    at: Option<usize>,
    window: &mut Window,
    cx: &mut Context<TemplateEditor>,
) {
    let choices = names.iter().cloned().map(Choice::new).collect();
    state.set_choices(choices, window, cx);
    if let Some(at) = at
        && state.selected(cx) != Some(at)
    {
        state.select(at, cx);
    }
}

/// What a plan or the Library fills.
fn slot(title: &'static str, what: &'static str, look: Look) -> Div {
    look.stack()
        .p(look.size(tokens::spacing::CONTROL_INSET))
        .rounded(look.size(tokens::radius::CONTROL))
        .border(gpui::px(tokens::border::SEPARATOR))
        .border_color(rgb(look.palette.border))
        .child(look.strong(title))
        .child(look.meta(what))
}
