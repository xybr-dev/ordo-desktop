//! The middle pane's editor of the selected Mass item (T3.9c): its name,
//! whether it is in this Mass, its review mark, and what its kind holds.
//!
//! Every change goes through a named operation of the domain and the planner's
//! session. A text is stored as it is typed, so nothing typed waits for a save
//! when another item is selected or the page is left.

mod cue_rows;
mod exchange_rows;
mod fix;
mod own_theme;
mod presentation;
mod psalm;
mod reading;
mod response;
mod song;
mod song_picker;
mod song_return;
mod song_words;
mod source;

use domain::{
    identity::{ExchangeId, MassItemId, MassPlanId, RevisionId, SectionId},
    mass_planning::{
        ChosenSong, CuePart, Evaluation, HeaderChoice, ItemContent, MassPlanError, MassPlans,
        Outcome, Override, PlanItem, Reason, Requirement,
    },
};
use gpui::{
    AnyElement, App, Context, Div, ParentElement, Role, SharedString, Stateful, Styled, Window,
    div, prelude::*, px, rgb,
};
use storage::MassPlanContent;
use ui::{
    primitives::{
        Availability,
        button::Button,
        field::Field,
        selection::{Select, SelectionState},
        text_area::TextArea,
    },
    tokens,
};

pub(in crate::masses) use cue_rows::CueList;
pub(in crate::masses) use exchange_rows::Part;
pub(in crate::masses) use psalm::PsalmText;
pub(in crate::masses) use reading::ReadingText;
pub(in crate::masses) use source::OpenInLibrary;

use crate::{
    library::{
        binding::{Input, InputSlot, TextHost, Texts},
        general_presentations::editor::Slot as SlideText,
        rows::{MoveFocus, Row, focus_once_drawn, move_and_remove},
        slides::Slides,
    },
    masses::{
        editing::{RETRY_BEFORE_CHOICE, StructureEditor},
        inspector::{PartOf, Shows},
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
    /// A text of the Responsorial Psalm.
    Psalm(MassItemId, PsalmText),
    /// The header of its own that a Psalm or response shows.
    Header(MassItemId),
    /// A text of one Slide of a General Presentation the item holds itself,
    /// named as the Library's editor names it.
    Slide(MassItemId, SlideText),
    /// The private delivery context of a General Presentation.
    Context(MassItemId),
    /// The title a Song item's identification Cue shows in this Mass.
    SongTitle(MassItemId),
    /// Its credits.
    SongCredits(MassItemId),
    /// The words of a section of the lyrics a Song item holds itself.
    Words(MassItemId, SectionId),
}

impl Slot {
    fn item(self) -> MassItemId {
        match self {
            Self::Name(item)
            | Self::Reading(item, _)
            | Self::Exchange(item, ..)
            | Self::Psalm(item, _)
            | Self::Header(item)
            | Self::Slide(item, _)
            | Self::Context(item)
            | Self::SongTitle(item)
            | Self::SongCredits(item)
            | Self::Words(item, _) => item,
        }
    }

    /// How the parts of `item` show this text; `None` when it is on no Slide of
    /// its own.
    fn part(self, item: &PlanItem) -> Option<PartOf> {
        let own = |own: bool| if own { Shows::Own } else { Shows::Not };
        let one = |part: CuePart| -> PartOf { Box::new(move |held| own(held == part)) };
        Some(match self {
            Self::Name(_) | Self::Context(_) => return None,
            Self::Reading(_, ReadingText::Title) => one(CuePart::ReadingIdentification),
            Self::Reading(_, ReadingText::Reference) => {
                let projected = matches!(item.content(),
                    ItemContent::Reading { reading, .. } if reading.projected);
                Box::new(move |held| match held {
                    CuePart::Passage if projected => Shows::Beside,
                    _ => own(held == CuePart::ReadingIdentification),
                })
            }
            Self::Reading(_, ReadingText::Acclamation) => one(CuePart::Acclamation),
            Self::Reading(_, ReadingText::Passage) => one(CuePart::Passage),
            Self::Exchange(_, id, Part::Prompt) => one(CuePart::Prompt(id)),
            Self::Exchange(_, id, Part::Response) => one(CuePart::Response(id)),
            Self::Psalm(_, PsalmText::Verse(id)) => one(CuePart::Verse(id)),
            // The refrain is the same wherever it is repeated.
            Self::Psalm(_, PsalmText::Reference | PsalmText::Refrain) | Self::Header(_) => {
                // A verse that is shown has the reference under it.
                let beside = matches!(self, Self::Psalm(_, PsalmText::Reference))
                    && matches!(item.content(),
                        ItemContent::Psalm { psalm, .. } if psalm.projected);
                Box::new(move |held| match held {
                    CuePart::OpeningRefrain | CuePart::RefrainAfter(_) | CuePart::Response(_) => {
                        Shows::Own
                    }
                    CuePart::Verse(_) if beside => Shows::Beside,
                    _ => Shows::Not,
                })
            }
            Self::Slide(_, text) => one(CuePart::Slide(text.slide()?)),
            Self::SongTitle(_) | Self::SongCredits(_) => one(CuePart::SongIdentification),
            Self::Words(_, section) => {
                let ItemContent::Song(content) = item.content() else {
                    return None;
                };
                let lyrics = content.song.as_ref().and_then(ChosenSong::lyrics)?;
                let sung = lyrics
                    .sequence
                    .iter()
                    .filter(|held| held.section == section);
                let sung: Vec<CuePart> = sung.map(|held| CuePart::Occurrence(held.id)).collect();
                Box::new(move |held| own(sung.contains(&held)))
            }
        })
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
            (Self::Exchange(_, id, part), ItemContent::Response { source, .. }) => {
                let held = source.content();
                let held = held.and_then(|held| held.exchanges.iter().find(|held| held.id == id));
                held.map_or_else(String::new, |held| part.read(held))
            }
            (Self::Psalm(_, text), ItemContent::Psalm { psalm, .. }) => text.read(psalm),
            (Self::Header(_), _) => match item.header() {
                Some(HeaderChoice::Own(text)) => text.clone(),
                _ => String::new(),
            },
            (Self::Slide(_, text), ItemContent::GeneralPresentation { source, .. }) => {
                let mut slides = source.content().into_iter().flat_map(|held| &held.slides);
                let held = slides.find(|held| Some(held.id) == text.slide());
                held.map_or_else(String::new, |held| text.of_slide(held))
            }
            (Self::Context(_), ItemContent::GeneralPresentation { context, .. }) => context
                .as_ref()
                .map_or_else(String::new, |said| said.for_operator().to_owned()),
            (Self::SongTitle(_), ItemContent::Song(content)) => {
                content.identification.title.clone().unwrap_or_default()
            }
            (Self::SongCredits(_), ItemContent::Song(content)) => {
                content.identification.credits.clone().unwrap_or_default()
            }
            (Self::Words(_, id), ItemContent::Song(content)) => {
                let lyrics = content.song.as_ref().and_then(ChosenSong::lyrics);
                let mut sections = lyrics.into_iter().flat_map(|lyrics| &lyrics.sections);
                let held = sections.find(|section| section.id == id);
                held.map_or_else(String::new, |section| section.lyrics.clone())
            }
            (
                Self::Reading(..)
                | Self::Exchange(..)
                | Self::Psalm(..)
                | Self::Slide(..)
                | Self::Context(_)
                | Self::SongTitle(_)
                | Self::SongCredits(_)
                | Self::Words(..),
                _,
            ) => String::new(),
        }
    }
}

impl InputSlot for Slot {
    fn is_line(self) -> bool {
        match self {
            Self::Name(_) | Self::Header(_) | Self::SongTitle(_) | Self::SongCredits(_) => true,
            Self::Reading(_, text) => text.is_line(),
            Self::Exchange(..) | Self::Context(_) | Self::Words(..) => false,
            Self::Psalm(_, text) => text == PsalmText::Reference,
            Self::Slide(_, text) => text.is_line(),
        }
    }
}

/// What the planner keeps to edit the selected item, for one visit.
#[derive(Default)]
pub(in crate::masses) struct ItemEditors {
    texts: Texts<Slot, ()>,
    /// Why what was typed last is not stored, and where.
    refused: Option<(Slot, SharedString)>,
    /// The item last drawn.
    shown: Option<MassItemId>,
    /// The input that takes the keyboard once it is drawn.
    focus_next: Option<Slot>,
    speakers: exchange_rows::Speakers,
    header_picker: Option<SelectionState>,
    /// The item whose header of its own was chosen and may have no words yet.
    own_header: Option<MassItemId>,
    shelf: source::Shelf,
    song: song::SongState,
    own_theme: own_theme::OwnTheme,
    /// The Slides of the content shown.
    slides: Slides,
    moves: MoveFocus,
    /// The Theme and pictures a General Presentation is drawn with.
    drawing: presentation::Drawing,
}

impl ItemEditors {
    /// The pictures of the Slides on screen.
    #[cfg(test)]
    pub(in crate::masses) fn slide_pictures(
        &self,
    ) -> &crate::library::general_presentations::pictures::Shown {
        self.drawing.shown()
    }

    /// Takes the textures of the decoded pictures back.
    pub(in crate::masses) fn release(&mut self, cx: &mut App) {
        std::mem::take(&mut self.drawing).release(cx);
    }

    /// Gives the keyboard to the first field of `item` once it is drawn.
    pub(in crate::masses) fn focus_first(&mut self, item: MassItemId) {
        self.focus_next = Some(Slot::Name(item));
    }

    /// What the Slides drawn beside the words say.
    #[cfg(test)]
    pub(in crate::masses) fn slide_bodies(&self) -> std::collections::BTreeSet<String> {
        self.slides.bodies()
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

/// Why a rule gives the result it gives.
pub(in crate::masses) fn rule_why(evaluation: Evaluation) -> String {
    match evaluation.reason {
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
    }
}

/// The rule's own answer for this Mass, and why.
fn rule_says(evaluation: Evaluation) -> String {
    let why = rule_why(evaluation);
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
        // A rename of the item left is over.
        if self.editors.shown.replace(id) != Some(id) {
            self.settled();
            self.editors.own_header = None;
            self.editors.shelf.close();
            self.editors.slides = Slides::default();
            self.editors.release(cx);
        }
        let head = self.item_head(item, look, window, cx);
        let review = self.review(item, look, cx);
        let inclusion = self.inclusion(item, look, cx);
        let says = |said: &'static str| {
            look.meta(said)
                .debug_selector(move || format!("item-shows-{said}"))
        };
        let mut sung = Vec::new();
        let content = match item.content() {
            ItemContent::Song(content) => {
                let (editor, names) = self.song_editor(item, content, look, window, cx);
                sung = names;
                editor
            }
            ItemContent::Reading { reading, .. } => {
                self.reading_editor(id, reading, absent(item), look, window, cx)
            }
            ItemContent::Psalm { header, psalm } => {
                self.psalm_editor(id, header, psalm, absent(item), look, window, cx)
            }
            ItemContent::Response { header, .. } => {
                self.response_editor(id, item, header, look, window, cx)
            }
            ItemContent::GeneralPresentation { context, source } => {
                let context = context.as_ref();
                self.presentation_editor(item, source, context, look, window, cx)
            }
            ItemContent::Hold => says(absent(item).unwrap_or(
                "The congregation sees a black screen. The next Cue then goes live as usual.",
            )),
            ItemContent::Blackout => says(absent(item).unwrap_or(
                "The congregation sees a black screen until you take Preview live with Space or B.",
            )),
            _ => self.summary(item, look),
        };
        // A checkpoint is one Cue, and there is nothing to choose.
        let checkpoint = matches!(item.content(), ItemContent::Hold | ItemContent::Blackout);
        let cues = (!checkpoint).then(|| self.cue_rows(id, &sung, look, window, cx));
        self.focus_pending(window, cx);
        look.column()
            .child(head)
            .children(review)
            .children(inclusion)
            .child(content)
            .children(cues)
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
            let refused = self.refused_line(slot, "item-name-refused".into(), look);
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

    /// The switch that says whether a passage or verses are projected.
    fn project_chip(
        &self,
        key: &'static str,
        label: &'static str,
        on: bool,
        look: Look,
        flip: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let planner = cx.weak_entity();
        let toggle = chip(key, label.to_owned(), on, look.environment, move |_, cx| {
            let _ = planner.update(cx, |planner, cx| flip(planner, cx));
        });
        let toggle = div().debug_selector(move || key.into()).child(toggle);
        div().flex().child(toggle)
    }

    /// A button that stays where it is, so it keeps the keyboard.
    fn action(
        &mut self,
        id: &'static str,
        label: &'static str,
        look: Look,
        press: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let planner = cx.weak_entity();
        let button = Button::new(id, label, look.environment)
            .on_surface(look.surface())
            .on_activate(move |window, cx| {
                let _ = planner.update(cx, |planner, cx| press(planner, window, cx));
            });
        self.part(id, look, div().flex().child(button), cx)
    }

    /// **Move up**, **Move down** and **Remove** of one row of a list.
    fn row_buttons(
        &mut self,
        row: &Row,
        removable: Availability,
        look: Look,
        moved: impl Fn(&mut Self, bool, &mut Window, &mut Context<Self>) -> bool + Clone + 'static,
        removed: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let moves = &mut self.editors.moves;
        let buttons = move_and_remove(row, moves, removable, look.environment, moved, removed, cx);
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap(look.size(tokens::spacing::RELATED))
            .children(buttons);
        let key = SharedString::from(format!("item-actions-{}", row.key));
        self.part(key, look, buttons, cx)
    }

    /// Why what was typed into `slot` is not stored, said under its field.
    fn refused_line(&self, slot: Slot, selector: String, look: Look) -> Option<Div> {
        let (_, why) = self
            .editors
            .refused
            .as_ref()
            .filter(|(of, _)| *of == slot)?;
        let line = look
            .meta(why.clone())
            .debug_selector(move || selector)
            .text_color(rgb(look.palette.warning));
        Some(line)
    }

    /// The bordered group of one row of a list, under its name. `key` tells one
    /// row from another wherever it stands, so a moved row's button keeps the
    /// keyboard.
    fn row_frame(&self, key: &str, selector: String, name: String, look: Look) -> Stateful<Div> {
        look.stack()
            .id(SharedString::from(format!("row-{key}")))
            .debug_selector(move || selector)
            .role(Role::Group)
            .aria_label(SharedString::from(name.clone()))
            .p(look.size(tokens::spacing::CONTROL_INSET))
            .rounded(look.size(tokens::radius::CONTROL))
            .border(px(tokens::border::SEPARATOR))
            .border_color(rgb(look.palette.border))
            .child(look.label(name))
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
                self.editors.refused = reason.map(|reason| (slot, reason));
            }
            Slot::Slide(id, text) => {
                let reason = self.slide_typed(id, text, &typed, cx);
                self.editors.refused = reason.map(|reason| (slot, reason));
            }
            Slot::Context(id) => self.context_typed(id, &typed, cx),
            Slot::Reading(id, text) => self.reading_typed(id, text, &typed, cx),
            Slot::Exchange(id, exchange, part) => {
                self.exchange_typed(id, exchange, part, &typed, cx);
            }
            Slot::Psalm(id, text) => self.psalm_typed(id, text, &typed, cx),
            Slot::Header(id) => self.header_typed(id, &typed, cx),
            Slot::SongTitle(_) | Slot::SongCredits(_) => self.song_typed(slot, &typed, cx),
            Slot::Words(id, section) => self.words_typed(id, section, &typed, cx),
        }
        // The input keeps what was typed, however the domain stored it.
        let content = self.draft().session.read(cx).content();
        let item = content.sections.item(slot.item());
        let part = item.and_then(|item| slot.part(item));
        let stored = item.map(|item| slot.read(item));
        self.editors.texts.wrote(slot, stored);
        if let Some(part) = part {
            self.inspector.update(cx, |inspector, cx| {
                inspector.seek(slot.item(), part, cx);
            });
        }
        cx.notify();
    }

    fn text_left(&mut self, slot: Slot, cx: &mut Context<Self>) {
        self.settled();
        self.flush(cx);
        if self
            .editors
            .refused
            .as_ref()
            .is_some_and(|(of, _)| *of == slot)
        {
            self.editors.refused = None;
            self.editors.texts.wrote(slot, None);
        }
        cx.notify();
    }
}
