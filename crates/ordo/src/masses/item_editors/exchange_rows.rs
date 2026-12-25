//! The exchanges a Mass item holds, row by row: who says each line, its prompt
//! and response, and adding, moving and removing one.

use std::collections::HashMap;

use domain::{
    identity::{ExchangeId, MassItemId},
    mass_planning::LocalContent,
    reusable_content::{Exchange, PromptSpeaker, Response, ResponseContent, ResponseSpeaker},
};
use gpui::{
    AnyElement, App, Context, Div, ParentElement, SharedString, Styled, Window, div, prelude::*,
};
use storage::MassPlanContent;
use ui::primitives::{
    Availability,
    button::Button,
    selection::{Choice, SelectionState},
};

use super::{
    Planner, Slot, shown,
    source::{Source, put},
};
use crate::{
    library::{
        responses_prayers::{prompt_speaker, response_speaker, set_prompt},
        rows::{Row, step_within},
    },
    masses::editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
    songs::store::fresh_entity,
    three_panes::{Look, PaneOwner as _},
};

/// One of the two lines of an exchange.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::masses) enum Part {
    Prompt,
    Response,
}

impl Part {
    pub(super) fn read(self, held: &Exchange) -> String {
        match self {
            Self::Prompt => held
                .prompt
                .as_ref()
                .map_or_else(String::new, |prompt| prompt.text.for_operator().to_owned()),
            Self::Response => held.response.text.clone(),
        }
    }

    /// Stores what was typed, exactly. `speaker` says a new prompt.
    fn write(self, held: &mut Exchange, typed: &str, speaker: PromptSpeaker) {
        match self {
            Self::Prompt => set_prompt(held, typed, speaker),
            Self::Response => held.response.text = typed.to_owned(),
        }
    }
}

/// The pickers of who says each line, and who says a prompt that has no words
/// yet.
#[derive(Default)]
pub(super) struct Speakers {
    pickers: HashMap<(ExchangeId, Part), SelectionState>,
    kept: HashMap<ExchangeId, PromptSpeaker>,
}

/// One list of exchanges of an item.
#[derive(Clone, Copy)]
pub(super) enum ExchangeList {
    /// Before the passage of a Reading.
    Opening(MassItemId),
    /// After it.
    Closing(MassItemId),
    /// Those of a response the item holds itself.
    Response(MassItemId),
}

impl ExchangeList {
    fn item(self) -> MassItemId {
        match self {
            Self::Opening(item) | Self::Closing(item) | Self::Response(item) => item,
        }
    }

    /// What starts the ids of a row's controls.
    fn word(self) -> &'static str {
        match self {
            Self::Opening(_) => "opening",
            Self::Closing(_) => "closing",
            Self::Response(_) => "exchange",
        }
    }

    /// `what` as a label of this list, such as "Opening prompt 1".
    fn label(self, what: &str) -> String {
        match self {
            Self::Opening(_) => format!("Opening {what}"),
            Self::Closing(_) => format!("Closing {what}"),
            Self::Response(_) => {
                let mut rest = what.chars();
                let first = rest.next().map(|first| first.to_ascii_uppercase());
                first.into_iter().chain(rest).collect()
            }
        }
    }

    /// One row, as in "opening exchange 1".
    fn row_name(self, number: usize) -> String {
        match self {
            Self::Opening(_) | Self::Closing(_) => format!("{} exchange {number}", self.word()),
            Self::Response(_) => format!("exchange {number}"),
        }
    }

    /// The id of a part of the list that `what` names.
    fn id(self, what: &str) -> String {
        match self {
            Self::Opening(_) | Self::Closing(_) => format!("reading-{what}"),
            Self::Response(_) => format!("response-{what}"),
        }
    }

    fn add_label(self) -> &'static str {
        match self {
            Self::Opening(_) => "Add opening exchange",
            Self::Closing(_) => "Add closing exchange",
            Self::Response(_) => "Add exchange",
        }
    }
}

/// The exchange `id`, wherever among `exchanges` it is.
fn find<'a>(
    exchanges: impl IntoIterator<Item = &'a mut Exchange>,
    id: ExchangeId,
) -> Option<&'a mut Exchange> {
    exchanges.into_iter().find(|held| held.id == id)
}

impl Planner {
    /// The response the item holds itself, and whether it is for this Mass
    /// only.
    fn own_response(&self, id: MassItemId, cx: &App) -> Option<(ResponseContent, bool)> {
        let content = self.draft().session.read(cx).content();
        let source = Source::of(content.sections.item(id)?.content())?;
        match source.held()? {
            (LocalContent::Response(held), own) => Some((held.clone(), own)),
            (LocalContent::Presentation(_), _) => None,
        }
    }

    fn exchanges_of(&self, list: ExchangeList, cx: &App) -> Vec<Exchange> {
        let reading = || self.reading(list.item(), cx).unwrap_or_default().exchanges;
        match list {
            ExchangeList::Opening(_) => reading().opening,
            ExchangeList::Closing(_) => reading().closing,
            ExchangeList::Response(id) => {
                let held = self.own_response(id, cx);
                held.map_or_else(Vec::new, |(held, _)| held.exchanges)
            }
        }
    }

    /// The working copy after `apply` to `list`, when that changes anything.
    fn exchanged(
        &mut self,
        list: ExchangeList,
        apply: impl FnOnce(&mut Vec<Exchange>),
        cx: &mut Context<Self>,
    ) -> Option<MassPlanContent> {
        let id = list.item();
        if let ExchangeList::Response(_) = list {
            let (mut response, own) = self.own_response(id, cx)?;
            apply(&mut response.exchanges);
            return self.after(put(id, own, LocalContent::Response(response)), cx);
        }
        let mut reading = self.reading(id, cx)?;
        let sides = &mut reading.exchanges;
        if let ExchangeList::Opening(_) = list {
            apply(&mut sides.opening);
        } else {
            apply(&mut sides.closing);
        }
        self.after(
            move |plans, plan, next| plans.set_reading(plan, next, id, reading),
            cx,
        )
    }

    /// One action on `list`, saved at once. Says whether it was.
    fn change_exchanges(
        &mut self,
        list: ExchangeList,
        apply: impl FnOnce(&mut Vec<Exchange>),
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(next) = self.exchanged(list, apply, cx) else {
            return false;
        };
        self.commit(next, RETRY_BEFORE_CHOICE, cx)
    }

    /// Stores what was typed into one line of an exchange.
    pub(super) fn exchange_typed(
        &mut self,
        id: MassItemId,
        exchange: ExchangeId,
        part: Part,
        typed: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some((mut response, own)) = self.own_response(id, cx) {
            if self.line_typed(&mut response.exchanges, exchange, part, typed) {
                self.type_in(put(id, own, LocalContent::Response(response)), cx);
            }
            return;
        }
        let Some(mut reading) = self.reading(id, cx) else {
            return;
        };
        let sides = &mut reading.exchanges;
        let all = sides.opening.iter_mut().chain(&mut sides.closing);
        if self.line_typed(all, exchange, part, typed) {
            self.type_in(
                move |plans, plan, next| plans.set_reading(plan, next, id, reading),
                cx,
            );
        }
    }

    /// Writes `typed` into its line among `exchanges`. Says whether it is there.
    fn line_typed<'a>(
        &mut self,
        exchanges: impl IntoIterator<Item = &'a mut Exchange>,
        exchange: ExchangeId,
        part: Part,
        typed: &str,
    ) -> bool {
        let Some(held) = find(exchanges, exchange) else {
            return false;
        };
        // Clearing a prompt's words drops it; who said it is kept here.
        if let (Part::Prompt, Some(prompt)) = (part, &held.prompt) {
            self.editors.speakers.kept.insert(exchange, prompt.speaker);
        }
        let speaker = self.speaker_of(exchange);
        part.write(held, typed, speaker);
        true
    }

    fn speaker_of(&self, exchange: ExchangeId) -> PromptSpeaker {
        let kept = self.editors.speakers.kept.get(&exchange);
        kept.copied().unwrap_or_default()
    }

    /// The exchanges of `list` under their heading, read only unless
    /// `editable`.
    #[allow(clippy::too_many_arguments, reason = "one list's content and frame")]
    pub(super) fn exchange_list(
        &mut self,
        list: ExchangeList,
        exchanges: &[Exchange],
        editable: bool,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = exchanges.len();
        let mut drawn = look.stack().child(look.strong(list.label("exchanges")));
        for (at, held) in exchanges.iter().enumerate() {
            let row = self.exchange_row(list, (at, count), held, editable, look, window, cx);
            drawn = drawn.child(row);
        }
        if !editable {
            let none = exchanges.is_empty().then(|| look.meta("None."));
            return drawn.children(none);
        }
        let planner = cx.weak_entity();
        let key = SharedString::from(list.id(&format!("add-{}", list.word())));
        let add = Button::new(key.clone(), list.add_label(), look.environment)
            .on_surface(look.surface())
            .on_activate(move |_, cx| {
                let _ = planner.update(cx, |planner, cx| planner.add_exchange(list, cx));
            });
        let add = self.part(key, look, div().flex().child(add), cx);
        drawn.child(add)
    }

    #[allow(clippy::too_many_arguments, reason = "one exchange's place and frame")]
    fn exchange_row(
        &mut self,
        list: ExchangeList,
        (at, count): (usize, usize),
        held: &Exchange,
        editable: bool,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, exchange, number) = (list.item(), held.id, at + 1);
        let word = list.word();
        let heading = list.label(&format!("exchange {number}"));
        let prompt = held.prompt.as_ref();
        let asked = prompt.map_or_else(|| self.speaker_of(exchange), |prompt| prompt.speaker);
        let answered = held.response.speaker;
        if !editable {
            let prompt = prompt.map(|prompt| {
                let label = format!("{} (operator only)", prompt_speaker(prompt.speaker));
                shown(label, Part::Prompt.read(held), look)
            });
            let label = format!("{} (projected)", response_speaker(answered));
            return look
                .stack()
                .child(look.label(heading))
                .children(prompt)
                .child(shown(label, Part::Response.read(held), look))
                .into_any_element();
        }
        let row = Row {
            key: exchange.entity().to_string().into(),
            named: list.row_name(number),
            number,
            count,
        };
        let actions = self.row_buttons(
            &row,
            Availability::Available,
            look,
            move |planner: &mut Self, up, window, cx| {
                planner.move_exchange(list, exchange, up, window, cx);
            },
            move |planner: &mut Self, window, cx| {
                planner.remove_exchange(list, exchange, window, cx);
            },
            cx,
        );
        let prompt_role = self.role_select(
            list,
            (exchange, Part::Prompt),
            format!("{word}-prompt-role-{number}"),
            list.label(&format!("prompt {number} role")),
            PromptSpeaker::ALL.map(prompt_speaker).as_slice(),
            PromptSpeaker::ALL
                .iter()
                .position(|speaker| *speaker == asked),
            look,
            cx,
        );
        let response_role = self.role_select(
            list,
            (exchange, Part::Response),
            format!("{word}-response-role-{number}"),
            list.label(&format!("response {number} role")),
            ResponseSpeaker::ALL.map(response_speaker).as_slice(),
            ResponseSpeaker::ALL
                .iter()
                .position(|speaker| *speaker == answered),
            look,
            cx,
        );
        let asking = self.input(
            Slot::Exchange(id, exchange, Part::Prompt),
            Part::Prompt.read(held),
            format!("{word}-prompt-{number}").into(),
            list.label(&format!("prompt {number} (operator only)")),
            look,
            window,
            cx,
        );
        let answering = self.input(
            Slot::Exchange(id, exchange, Part::Response),
            Part::Response.read(held),
            format!("{word}-response-{number}").into(),
            list.label(&format!("response {number} (projected)")),
            look,
            window,
            cx,
        );
        let selector = list.id(&format!("{word}-{number}"));
        self.row_frame(selector, heading, look)
            .child(actions)
            .child(prompt_role)
            .child(asking)
            .child(response_role)
            .child(answering)
            .into_any_element()
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one selector's whole description"
    )]
    fn role_select(
        &mut self,
        list: ExchangeList,
        of: (ExchangeId, Part),
        key: String,
        label: String,
        names: &[&'static str],
        selected: Option<usize>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pickers = &mut self.editors.speakers.pickers;
        let state = pickers
            .entry(of)
            .or_insert_with(|| {
                let choices = names.iter().map(|name| Choice::new(*name)).collect();
                SelectionState::new(choices, None, cx)
            })
            .clone();
        let choose = move |planner: &mut Self, at, cx: &mut Context<Self>| {
            planner.choose_speaker(list, of, at, cx);
        };
        let selected = selected.unwrap_or_default();
        self.picker(key, label, &state, selected, look, choose, cx)
    }

    /// Who says the prompt or the response of an exchange. `at` is the choice
    /// in its picker.
    fn choose_speaker(
        &mut self,
        list: ExchangeList,
        (exchange, part): (ExchangeId, Part),
        at: usize,
        cx: &mut Context<Self>,
    ) {
        let prompt = PromptSpeaker::ALL.get(at).copied();
        let prompt = prompt.filter(|_| part == Part::Prompt);
        let response = ResponseSpeaker::ALL.get(at).copied();
        let response = response.filter(|_| part == Part::Response);
        if let Some(speaker) = prompt {
            self.editors.speakers.kept.insert(exchange, speaker);
        }
        self.change_exchanges(
            list,
            |exchanges| {
                let Some(held) = find(exchanges, exchange) else {
                    return;
                };
                if let (Some(speaker), Some(prompt)) = (prompt, held.prompt.as_mut()) {
                    prompt.speaker = speaker;
                }
                if let Some(speaker) = response {
                    held.response.speaker = speaker;
                }
            },
            cx,
        );
        cx.notify();
    }

    fn add_exchange(&mut self, list: ExchangeList, cx: &mut Context<Self>) {
        let exchange = ExchangeId::from_entity(fresh_entity());
        let added = self.change_exchanges(
            list,
            |exchanges| {
                exchanges.push(Exchange {
                    id: exchange,
                    prompt: None,
                    response: Response::default(),
                });
            },
            cx,
        );
        if added {
            let prompt = Slot::Exchange(list.item(), exchange, Part::Prompt);
            self.editors.focus_next = Some(prompt);
            cx.notify();
        }
    }

    fn move_exchange(
        &mut self,
        list: ExchangeList,
        exchange: ExchangeId,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let exchanges = self.exchanges_of(list, cx);
        let Some(at) = exchanges.iter().position(|held| held.id == exchange) else {
            return;
        };
        let home = self.panes().middle_focus().clone();
        let Some(to) = step_within(at, up, exchanges.len(), &home, window, cx) else {
            return;
        };
        self.change_exchanges(list, |exchanges| exchanges.swap(at, to), cx);
    }

    /// Removes an exchange; its toast has **Undo**.
    fn remove_exchange(
        &mut self,
        list: ExchangeList,
        exchange: ExchangeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let exchanges = self.exchanges_of(list, cx);
        let Some(at) = exchanges.iter().position(|held| held.id == exchange) else {
            return;
        };
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        let remove = |exchanges: &mut Vec<Exchange>| {
            exchanges.remove(at);
        };
        let Some(next) = self.exchanged(list, remove, cx) else {
            return;
        };
        let done = format!("Removed {}.", list.row_name(at + 1));
        self.commit_undoably(next, done.into(), None, RETRY_BEFORE_CHOICE, cx);
    }
}
