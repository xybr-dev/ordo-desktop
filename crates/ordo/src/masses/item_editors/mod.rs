//! The middle pane's editor of the selected Mass item (T3.9c): its name,
//! whether it is in this Mass, its review mark, and what its kind holds.
//!
//! Every change goes through a named operation of the domain and the planner's
//! session. A text is stored as it is typed, so nothing typed waits for a save
//! when another item is selected or the page is left.

mod exchange_rows;
mod reading;

use domain::{
    identity::{ExchangeId, MassItemId, MassPlanId, RevisionId},
    mass_planning::{
        Evaluation, ItemContent, MassPlanError, MassPlans, Outcome, Override, PlanItem, Reason,
        Requirement,
    },
};
use gpui::{
    AnyElement, Context, Div, ParentElement, SharedString, Styled, Window, div, prelude::*, rgb,
};
use storage::MassPlanContent;
use ui::primitives::{
    button::Button,
    field::Field,
    selection::{Select, SelectionState},
    text_area::TextArea,
};

pub(in crate::masses) use exchange_rows::Part;
pub(in crate::masses) use reading::ReadingText;

use crate::{
    library::{
        binding::{Input, InputSlot, TextHost, Texts},
        rows::focus_once_drawn,
    },
    masses::{
        editing::{RETRY_BEFORE_CHOICE, StructureEditor},
        planner::{Planner, items},
        shared::ROLES,
        templates::cards::{day_label, season_label},
    },
    songs::arrangement_details::{chip, chip_row},
    three_panes::{Look, PaneOwner},
};

/// One text of an item that an input edits.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::masses) enum Slot {
    /// The operator's name for the item.
    Name(MassItemId),
    /// A text of a Reading.
    Reading(MassItemId, ReadingText),
    /// One line of an exchange.
    Exchange(MassItemId, ExchangeId, Part),
}

impl Slot {
    fn item(self) -> MassItemId {
        match self {
            Self::Name(item) | Self::Reading(item, _) | Self::Exchange(item, ..) => item,
        }
    }

    /// The stored text of `item`; empty when there is none.
    fn read(self, item: &PlanItem) -> String {
        match (self, item.content()) {
            (Self::Name(_), _) => item.title().for_operator().to_owned(),
            (Self::Reading(_, text), ItemContent::Reading { reading, .. }) => text.read(reading),
            (Self::Exchange(_, id, part), ItemContent::Reading { reading, .. }) => {
                let held = reading.exchanges.iter().find(|held| held.id == id);
                held.map_or_else(String::new, |held| part.read(held))
            }
            (Self::Reading(..) | Self::Exchange(..), _) => String::new(),
        }
    }
}

impl InputSlot for Slot {
    fn is_line(self) -> bool {
        match self {
            Self::Name(_) => true,
            Self::Reading(_, text) => text.is_line(),
            Self::Exchange(..) => false,
        }
    }
}

/// What the planner keeps to edit the selected item, for one visit.
#[derive(Default)]
pub(in crate::masses) struct ItemEditors {
    texts: Texts<Slot, ()>,
    /// Why the name typed last is not stored, and whose it is.
    refused: Option<(MassItemId, SharedString)>,
    /// The item last drawn.
    shown: Option<MassItemId>,
    /// The input that takes the keyboard once it is drawn.
    focus_next: Option<Slot>,
    speakers: exchange_rows::Speakers,
    counted: reading::Counted,
}

impl ItemEditors {
    /// Gives the keyboard to the first field of `item` once it is drawn.
    pub(in crate::masses) fn focus_first(&mut self, item: MassItemId) {
        self.focus_next = Some(Slot::Name(item));
    }

    /// The input of `slot`, once drawn.
    #[cfg(test)]
    pub(in crate::masses) fn input_of(&self, slot: Slot) -> Option<Input> {
        self.texts.input(slot)
    }
}

/// What the pane says instead of what the congregation sees, when the item
/// isn't known to be in the Mass.
fn absent(item: &PlanItem) -> Option<&'static str> {
    match item.inclusion().effective() {
        Outcome::Included => None,
        Outcome::Omitted => {
            Some("It is left out of this Mass, so the congregation sees nothing of it.")
        }
        Outcome::Unresolved => Some("Whether it is in this Mass is not decided yet."),
    }
}

/// The rule's own answer for this Mass, and why.
fn rule_says(evaluation: Evaluation) -> String {
    let why = match evaluation.reason {
        Reason::Matched { day, season } => {
            let day = day.map(day_label).into_iter();
            let named: Vec<_> = day.chain(season.map(season_label)).collect();
            format!("this Celebration is {}", named.join(", "))
        }
        Reason::Missing { day, season } => {
            let missing = match (day, season) {
                (true, true) => "day or season",
                (true, false) => "day",
                _ => "season",
            };
            format!("this Celebration has no {missing} the rule needs")
        }
        Reason::NotMatched | Reason::Unconditional => {
            "this Celebration doesn\u{2019}t match it".to_owned()
        }
    };
    let outcome = items::outcome_word(evaluation.outcome);
    format!("The rule says {outcome}: {why}.")
}

/// A text the operator can't change, under its label.
fn shown(label: impl Into<SharedString>, value: String, look: Look) -> Div {
    let value = if value.is_empty() {
        "None".to_owned()
    } else {
        value
    };
    let selector = format!("item-shown-{value}");
    look.stack()
        .child(look.label(label))
        .child(div().debug_selector(move || selector).child(value))
}

impl Planner {
    /// The editor of `item`, or what it holds when its kind has none yet.
    pub(in crate::masses) fn item_pane(
        &mut self,
        item: &PlanItem,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = item.id();
        // A rename of the item left is over, and so is its Slide count.
        if self.editors.shown.replace(id) != Some(id) {
            self.settled();
            self.editors.counted = Default::default();
        }
        let head = self.item_head(item, look, window, cx);
        let review = self.review(item, look, cx);
        let inclusion = self.inclusion(item, look, cx);
        let says = |said: &'static str| {
            look.meta(said)
                .debug_selector(move || format!("item-shows-{said}"))
        };
        let content = match item.content() {
            ItemContent::Reading { reading, .. } => {
                self.reading_editor(id, reading, absent(item), look, window, cx)
            }
            ItemContent::Hold => says(absent(item).unwrap_or(
                "The congregation sees a black screen. The next Cue then goes live as usual.",
            )),
            ItemContent::Blackout => says(absent(item).unwrap_or(
                "The congregation sees a black screen until you take Preview live with Space or B.",
            )),
            _ => self.summary(item, look, cx),
        };
        self.focus_pending(window, cx);
        look.column()
            .child(head)
            .children(review)
            .children(inclusion)
            .child(content)
    }

    /// The kind of the item and its name.
    fn item_head(
        &mut self,
        item: &PlanItem,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (kind, _) = items::kind_of(item.content());
        let mut said = vec![kind];
        if let ItemContent::Reading {
            role: Some(role), ..
        } = item.content()
        {
            let named = ROLES.iter().find(|(held, _)| held == role);
            said.extend(named.map(|(_, name)| *name));
        }
        said.push(items::requirement_word(item.requirement()));
        let said = said.join(" \u{b7} ");
        let selector = format!("item-kind-{said}");
        let id = item.id();
        let name = if self.editable() {
            let slot = Slot::Name(id);
            let label = "Name in the outline (operator only)".to_owned();
            let stored = slot.read(item);
            let input = self.input(slot, stored, "item-name".into(), label, look, window, cx);
            let refused = self.editors.refused.as_ref().filter(|(of, _)| *of == id);
            let refused = refused.map(|(_, reason)| {
                look.meta(reason.clone())
                    .debug_selector(|| "item-name-refused".into())
                    .text_color(rgb(look.palette.warning))
            });
            look.stack().child(input).children(refused)
        } else {
            look.stack()
                .child(look.strong(item.title().for_operator().to_owned()))
        };
        look.stack()
            .child(look.meta(said).debug_selector(move || selector))
            .child(name)
    }

    /// The review mark, why it is there, and the way to clear it.
    fn review(
        &mut self,
        item: &PlanItem,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !item.needs_review() {
            return None;
        }
        let why = match (item.content(), item.requirement()) {
            (ItemContent::Reading { .. } | ItemContent::Psalm { .. }, _) => {
                "It was carried over from another Mass or language. Check that it is right for \
                 this Celebration."
            }
            (_, Requirement::Conditional(rule)) if !rule.seasons().is_empty() => {
                "It was carried over from a Mass in another season. Check that it still belongs."
            }
            _ => "Its words were written for another Mass. Check that they are right for this one.",
        };
        let mut part = look
            .stack()
            .child(look.strong("Needs review"))
            .child(look.meta(why));
        if self.editable() {
            let id = item.id();
            part = part.child(self.gone_once_pressed(
                "item-reviewed",
                "Mark as reviewed",
                move |plans, plan, next| plans.clear_review(plan, next, id),
                look,
                cx,
            ));
        }
        Some(self.part("item-review", look, part, cx))
    }

    /// Whether an optional or conditional item is in this Mass.
    fn inclusion(
        &mut self,
        item: &PlanItem,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let by_rule = match item.requirement() {
            Requirement::Conditional(_) => true,
            Requirement::Optional => false,
            Requirement::Required | Requirement::Always => return None,
        };
        let (id, inclusion) = (item.id(), item.inclusion());
        let held = inclusion.effective();
        let mut part = look.stack().child(look.label("In this Mass"));
        if self.editable() {
            let chips = [
                ("Include", Override::Include, Outcome::Included),
                ("Omit", Override::Omit, Outcome::Omitted),
            ]
            .map(|(label, choice, outcome)| {
                let on = held == outcome;
                let planner = cx.weak_entity();
                let selector = format!("item-{label}");
                let button = chip(
                    SharedString::from(selector.clone()),
                    label.to_owned(),
                    on,
                    look.environment,
                    move |_, cx| {
                        let _ = planner.update(cx, |planner, cx| {
                            if !on {
                                planner.act(
                                    move |plans, plan, next| {
                                        plans.set_override(plan, next, id, Some(choice))
                                    },
                                    cx,
                                );
                            }
                        });
                    },
                );
                div().debug_selector(move || selector).child(button)
            });
            part = part.child(chip_row(look.environment).children(chips));
        } else {
            part = part.child(div().child(items::outcome_word(held)));
        }
        let said = if by_rule {
            rule_says(inclusion.automatic())
        } else {
            "It is in the Mass unless you omit it.".to_owned()
        };
        let selector = format!("item-rule-{said}");
        part = part.child(look.meta(said).debug_selector(move || selector));
        if self.editable() && inclusion.operator().is_some() {
            let label = if by_rule {
                "Follow the rule"
            } else {
                "Use the default"
            };
            part = part.child(self.gone_once_pressed(
                "item-follow",
                label,
                move |plans, plan, next| plans.set_override(plan, next, id, None),
                look,
                cx,
            ));
        }
        Some(self.part("item-inclusion", look, part, cx))
    }

    /// A button that goes away once pressed, so the keyboard goes to the pane
    /// first, from where it still scrolls and Undo reaches the Mass.
    fn gone_once_pressed(
        &self,
        id: &'static str,
        label: &'static str,
        operation: impl Fn(&mut MassPlans, MassPlanId, RevisionId) -> Result<(), MassPlanError>
        + Copy
        + 'static,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Div {
        let planner = cx.weak_entity();
        let button = Button::new(id, label, look.environment)
            .on_surface(look.surface())
            .on_activate(move |window, cx| {
                let _ = planner.update(cx, |planner, cx| {
                    window.focus(&planner.panes().middle_focus().clone(), cx);
                    planner.act(operation, cx);
                });
            });
        div().flex().child(button)
    }

    /// A selector showing `selected`.
    #[allow(
        clippy::too_many_arguments,
        reason = "one selector's whole description"
    )]
    fn picker(
        &mut self,
        key: String,
        label: String,
        state: &SelectionState,
        selected: usize,
        look: Look,
        choose: impl Fn(&mut Self, usize, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if state.selected(cx) != Some(selected) {
            state.select(selected, cx);
        }
        let key = SharedString::from(key);
        let planner = cx.weak_entity();
        let select = Select::new(key.clone(), label, state, look.environment)
            .on_surface(look.surface())
            .on_select(move |chosen, _, cx| {
                if let Some(at) = chosen {
                    let _ = planner.update(cx, |planner, cx| choose(planner, at, cx));
                }
            });
        let selector = key.clone();
        let select = div()
            .debug_selector(move || selector.to_string())
            .child(select);
        self.part(key, look, div().flex().child(select), cx)
    }

    /// The field or text area of `slot`, showing `stored`.
    #[allow(clippy::too_many_arguments, reason = "one input's whole description")]
    fn input(
        &mut self,
        slot: Slot,
        stored: String,
        key: SharedString,
        label: String,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (input, _) = self.editors.texts.bind(slot, stored, window, cx);
        let shown = div();
        let shown = match input {
            Input::Line(state) => shown.child(
                Field::new(key.clone(), label, &state, look.environment)
                    .fill()
                    .joins_pasted_lines()
                    .on_surface(look.surface()),
            ),
            Input::Area(state) => shown.child(
                TextArea::new(key.clone(), label, &state, look.environment)
                    .rows(2, 12)
                    .on_surface(look.surface()),
            ),
        };
        self.part(key, look, shown, cx)
    }

    fn focus_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slot) = self.editors.focus_next else {
            return;
        };
        let Some(input) = self.editors.texts.input(slot) else {
            return;
        };
        self.editors.focus_next = None;
        // A new item's name is its kind's, to be typed over.
        if let (Input::Line(field), Slot::Name(_)) = (&input, slot) {
            field.select_all(window, cx);
        }
        focus_once_drawn(input, window, cx);
    }

    /// The working copy after `operation`, when that changes anything.
    fn after(
        &mut self,
        operation: impl FnOnce(&mut MassPlans, MassPlanId, RevisionId) -> Result<(), MassPlanError>,
        cx: &mut Context<Self>,
    ) -> Option<MassPlanContent> {
        if !self.editable() {
            return None;
        }
        // A name being typed is a rename of its own.
        self.settled();
        let content = self.draft().session.read(cx).content().clone();
        self.named(&content, operation, cx)
            .filter(|next| *next != content)
    }

    /// Stores what a keystroke changed, in its typing session's step of Undo.
    fn type_in(
        &mut self,
        operation: impl FnOnce(&mut MassPlans, MassPlanId, RevisionId) -> Result<(), MassPlanError>,
        cx: &mut Context<Self>,
    ) {
        let Some(next) = self.after(operation, cx) else {
            return;
        };
        self.draft().session.clone().update(cx, |session, cx| {
            session.text_edited(|content| *content = next, cx);
        });
    }

    /// One action, saved at once as its own step of Undo.
    fn act(
        &mut self,
        operation: impl FnOnce(&mut MassPlans, MassPlanId, RevisionId) -> Result<(), MassPlanError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(next) = self.after(operation, cx) else {
            return false;
        };
        self.commit(next, RETRY_BEFORE_CHOICE, cx)
    }
}

impl TextHost<Slot> for Planner {
    fn text_changed(&mut self, slot: Slot, cx: &mut Context<Self>) {
        let Some(input) = self.editors.texts.input(slot) else {
            return;
        };
        let typed = input.value(cx).to_string();
        match slot {
            Slot::Name(id) => {
                let reason = self.name_typed(id, &typed, cx);
                self.editors.refused = reason.map(|reason| (id, reason));
            }
            Slot::Reading(id, text) => self.reading_typed(id, text, &typed, cx),
            Slot::Exchange(id, exchange, part) => {
                self.exchange_typed(id, exchange, part, &typed, cx);
            }
        }
        // The input keeps what was typed, however the domain stored it.
        let content = self.draft().session.read(cx).content();
        let stored = content
            .sections
            .item(slot.item())
            .map(|item| slot.read(item));
        self.editors.texts.wrote(slot, stored);
        cx.notify();
    }

    fn text_left(&mut self, slot: Slot, cx: &mut Context<Self>) {
        self.settled();
        self.flush(cx);
        if let Slot::Name(id) = slot
            && self
                .editors
                .refused
                .as_ref()
                .is_some_and(|(of, _)| *of == id)
        {
            self.editors.refused = None;
            self.editors.texts.wrote(slot, None);
        }
        cx.notify();
    }
}
