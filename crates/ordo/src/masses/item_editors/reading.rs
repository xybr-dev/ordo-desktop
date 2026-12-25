//! The editor of a Reading: what is said before it, its title, reference,
//! acclamation and passage, whether the congregation is shown the passage, and
//! what is said after it, in the order they are presented.

use domain::{
    identity::{ExchangeId, MassItemId},
    mass_planning::{ItemContent, MassPlans, ReadingContent, ReadingExchanges},
    pagination::{slide_body, slides},
    private_text::PrivateText,
    reusable_content::{Exchange, PromptSpeaker, Response, ResponseSpeaker},
};
use gpui::{
    AnyElement, Context, Div, ParentElement, Role, SharedString, Styled, Task, Window, div,
    prelude::*, rgb,
};
use rendering::{ResolvedTheme, TemplateContent, TemplateKind, divide};
use ui::{
    primitives::{
        Availability,
        button::Button,
        selection::{Choice, Select, SelectionState},
    },
    tokens,
};

use super::{Planner, Slot, shown};
use crate::{
    library::{
        responses_prayers::{prompt_speaker, response_speaker, set_prompt},
        rows::{Row, move_and_remove, step_within},
    },
    masses::editing::{RETRY_BEFORE_CHOICE, StructureEditor as _},
    songs::{arrangement_details::chip, store::fresh_entity},
    themes::parish_theme,
    three_panes::{Look, PaneOwner as _},
};

/// One typed text of a Reading.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::masses) enum ReadingText {
    Title,
    Reference,
    Acclamation,
    Passage,
    Prompt(ExchangeId),
    Response(ExchangeId),
}

impl ReadingText {
    pub(super) fn is_line(self) -> bool {
        matches!(self, Self::Title | Self::Reference)
    }

    pub(super) fn read(self, reading: &ReadingContent) -> String {
        let exchange = |id| reading.exchanges.iter().find(|held| held.id == id);
        let found = match self {
            Self::Title => reading.title.as_deref(),
            Self::Reference => reading.reference.as_deref(),
            Self::Acclamation => reading.acclamation.as_ref().map(|said| said.text.as_str()),
            Self::Passage => reading.text.as_ref().map(PrivateText::for_operator),
            Self::Prompt(id) => exchange(id)
                .and_then(|held| held.prompt.as_ref())
                .map(|prompt| prompt.text.for_operator()),
            Self::Response(id) => exchange(id).map(|held| held.response.text.as_str()),
        };
        found.unwrap_or_default().to_owned()
    }

    /// Puts what was typed, exactly, into `reading`. A blank text is dropped by
    /// the domain. `speaker` says a new prompt.
    fn write(self, reading: &mut ReadingContent, typed: &str, speaker: PromptSpeaker) {
        match self {
            Self::Title => reading.title = Some(typed.to_owned()),
            Self::Reference => reading.reference = Some(typed.to_owned()),
            Self::Acclamation => {
                let said = reading.acclamation.take();
                reading.acclamation = Some(Response {
                    speaker: said.map(|said| said.speaker).unwrap_or_default(),
                    text: typed.to_owned(),
                });
            }
            Self::Passage => reading.text = Some(PrivateText::from(typed)),
            Self::Prompt(id) => {
                if let Some(held) = exchange_mut(&mut reading.exchanges, id) {
                    set_prompt(held, typed, speaker);
                }
            }
            Self::Response(id) => {
                if let Some(held) = exchange_mut(&mut reading.exchanges, id) {
                    held.response.text = typed.to_owned();
                }
            }
        }
    }
}

fn exchange_mut(exchanges: &mut ReadingExchanges, id: ExchangeId) -> Option<&mut Exchange> {
    let mut all = exchanges.opening.iter_mut().chain(&mut exchanges.closing);
    all.find(|held| held.id == id)
}

/// Whether a selector chooses who says the prompt or the response.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum RoleOf {
    Prompt,
    Response,
}

/// Before or after the passage.
#[derive(Clone, Copy)]
enum Around {
    Opening,
    Closing,
}

impl Around {
    fn of(self, exchanges: &mut ReadingExchanges) -> &mut Vec<Exchange> {
        match self {
            Self::Opening => &mut exchanges.opening,
            Self::Closing => &mut exchanges.closing,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Opening => "opening",
            Self::Closing => "closing",
        }
    }

    fn capital(self) -> &'static str {
        match self {
            Self::Opening => "Opening",
            Self::Closing => "Closing",
        }
    }
}

/// How many Slides the projected passage makes, counted off the GPUI thread.
/// The last count stays until the next one is there.
#[derive(Default)]
pub(super) struct Counted {
    /// The passage, reference and Theme generation last asked about.
    asked: Option<(String, Option<String>, u64)>,
    slides: Option<usize>,
    _counting: Option<Task<()>>,
}

/// The Slides of a passage: one for each run its blank lines delimit, and more
/// where a run is too tall for one.
fn passage_slides(text: &str, reference: Option<&str>, theme: &ResolvedTheme) -> usize {
    let runs = slides(text);
    let screens = runs.iter().map(|run| {
        let content = TemplateContent {
            kind: TemplateKind::ReadingPassage,
            header: None,
            body: slide_body(text, run),
            footer: reference.map(str::to_owned),
            image: None,
        };
        divide(&content, theme).len()
    });
    screens.sum()
}

impl Planner {
    fn reading(&self, id: MassItemId, cx: &Context<Self>) -> Option<ReadingContent> {
        let content = self.draft().session.read(cx).content();
        match content.sections.item(id)?.content() {
            ItemContent::Reading { reading, .. } => Some(reading.clone()),
            _ => None,
        }
    }

    pub(super) fn reading_typed(
        &mut self,
        id: MassItemId,
        text: ReadingText,
        typed: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(mut reading) = self.reading(id, cx) else {
            return;
        };
        let mut speaker = PromptSpeaker::default();
        if let ReadingText::Prompt(exchange) = text {
            // Clearing the words drops the prompt; who said it is kept here.
            let held = reading.exchanges.iter().find(|held| held.id == exchange);
            if let Some(prompt) = held.and_then(|held| held.prompt.as_ref()) {
                self.editors.speakers.insert(exchange, prompt.speaker);
            }
            speaker = self.speaker_of(exchange);
        }
        text.write(&mut reading, typed, speaker);
        self.type_in(
            move |plans, plan, next| plans.set_reading(plan, next, id, reading),
            cx,
        );
    }

    fn speaker_of(&self, exchange: ExchangeId) -> PromptSpeaker {
        let chosen = self.editors.speakers.get(&exchange);
        chosen.copied().unwrap_or_default()
    }

    /// One action on the Reading of `id`.
    fn change_reading(
        &mut self,
        id: MassItemId,
        apply: impl FnOnce(&mut ReadingContent),
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut reading) = self.reading(id, cx) else {
            return false;
        };
        apply(&mut reading);
        self.act(
            move |plans, plan, next| plans.set_reading(plan, next, id, reading),
            cx,
        )
    }

    pub(super) fn reading_editor(
        &mut self,
        id: MassItemId,
        reading: &ReadingContent,
        absent: Option<&'static str>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let opening = &reading.exchanges.opening;
        let opening = self.exchange_list(id, Around::Opening, opening, look, window, cx);
        let lines = [
            (
                ReadingText::Title,
                "reading-title",
                "Proclamation title (projected)",
            ),
            (
                ReadingText::Reference,
                "reading-reference",
                "Reference (projected)",
            ),
            (
                ReadingText::Acclamation,
                "reading-acclamation",
                "Acclamation (projected)",
            ),
        ];
        let [title, reference, acclamation] = lines.map(|(text, key, label)| {
            self.reading_text(id, text, reading, (key, label), look, window, cx)
        });
        let label = if reading.projected {
            "Passage (projected)"
        } else {
            "Passage (operator only)"
        };
        let passage = self.reading_text(
            id,
            ReadingText::Passage,
            reading,
            ("reading-passage", label),
            look,
            window,
            cx,
        );
        let project = self.projection(id, reading, absent, look, cx);
        let closing = &reading.exchanges.closing;
        let closing = self.exchange_list(id, Around::Closing, closing, look, window, cx);
        look.column()
            .child(opening)
            .child(title)
            .child(reference)
            .child(
                look.stack().child(acclamation).child(
                    look.meta("What the congregation says between the title and the passage."),
                ),
            )
            .child(
                look.stack()
                    .child(passage)
                    .child(look.meta("Blank lines divide the passage into Slides.")),
            )
            .child(project)
            .child(closing)
    }

    /// One text of the Reading, with its selector and label.
    #[allow(clippy::too_many_arguments, reason = "one input's place and frame")]
    fn reading_text(
        &mut self,
        id: MassItemId,
        text: ReadingText,
        reading: &ReadingContent,
        (key, label): (&'static str, &'static str),
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let stored = text.read(reading);
        if !self.editable() {
            return shown(label, stored, look).into_any_element();
        }
        let slot = Slot::Reading(id, text);
        self.input(slot, stored, key.into(), label.to_owned(), look, window, cx)
    }

    /// **Project the reading**, and what the congregation then sees.
    fn projection(
        &mut self,
        id: MassItemId,
        reading: &ReadingContent,
        absent: Option<&'static str>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let projected = reading.projected;
        let said = match (absent, reading.projected_passage()) {
            (Some(absent), _) => absent.to_owned(),
            (None, Some(passage)) => {
                match self.count_slides(passage, reading.reference.as_deref(), cx) {
                    Some(1) => "The congregation sees the passage, as 1 Slide.".to_owned(),
                    Some(count) => format!("The congregation sees the passage, as {count} Slides."),
                    None => "Counting the passage\u{2019}s Slides\u{2026}".to_owned(),
                }
            }
            (None, None) if projected => "There is no passage to project yet.".to_owned(),
            (None, None) => match (&reading.title, &reading.reference) {
                (Some(_), _) => "The congregation sees only the title while the passage is read.",
                (None, Some(_)) => {
                    "The congregation sees only the reference while the passage is read."
                }
                (None, None) => {
                    "Nothing can be shown while the passage is read: add a title or a reference."
                }
            }
            .to_owned(),
        };
        let selector = format!("reading-shows-{said}");
        let mut part = look.stack();
        if self.editable() {
            let planner = cx.weak_entity();
            let toggle = chip(
                "reading-project",
                "Project the reading".to_owned(),
                projected,
                look.environment,
                move |_, cx| {
                    let _ = planner.update(cx, |planner, cx| {
                        planner.change_reading(id, |reading| reading.projected = !projected, cx);
                    });
                },
            );
            let toggle = div()
                .debug_selector(|| "reading-project".into())
                .child(toggle);
            part = part.child(div().flex().child(toggle));
        }
        let part = part.child(look.meta(said).debug_selector(move || selector));
        self.part("reading-projection", look, part, cx)
    }

    /// The Slides of `passage`, or `None` while they are being counted.
    fn count_slides(
        &mut self,
        passage: &str,
        reference: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let parish = parish_theme(cx);
        let (generation, theme) = (parish.generation(), parish.theme().clone());
        let asked = (passage.to_owned(), reference.map(str::to_owned), generation);
        if self.editors.counted.asked.as_ref() != Some(&asked) {
            let (text, reference) = (asked.0.clone(), asked.1.clone());
            let counting = cx.spawn(async move |planner, cx| {
                let count = cx
                    .background_executor()
                    .spawn(async move { passage_slides(&text, reference.as_deref(), &theme) })
                    .await;
                let _ = planner.update(cx, |planner, cx| {
                    planner.editors.counted.slides = Some(count);
                    cx.notify();
                });
            });
            self.editors.counted = Counted {
                asked: Some(asked),
                slides: self.editors.counted.slides,
                _counting: Some(counting),
            };
        }
        self.editors.counted.slides
    }

    fn exchange_list(
        &mut self,
        id: MassItemId,
        around: Around,
        exchanges: &[Exchange],
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = exchanges.len();
        let mut list = look
            .stack()
            .child(look.strong(format!("{} exchanges", around.capital())));
        for (at, held) in exchanges.iter().enumerate() {
            let row = self.exchange_row(id, around, (at, count), held, look, window, cx);
            list = list.child(row);
        }
        if !self.editable() {
            let none = exchanges.is_empty().then(|| look.meta("None."));
            return list.children(none);
        }
        let planner = cx.weak_entity();
        let key = SharedString::from(format!("reading-add-{}", around.word()));
        let label = match around {
            Around::Opening => "Add opening exchange",
            Around::Closing => "Add closing exchange",
        };
        let add = Button::new(key.clone(), label, look.environment)
            .on_surface(look.surface())
            .on_activate(move |_, cx| {
                let _ = planner.update(cx, |planner, cx| planner.add_exchange(id, around, cx));
            });
        let add = self.part(key, look, div().flex().child(add), cx);
        list.child(add)
    }

    #[allow(clippy::too_many_arguments, reason = "one exchange's place and frame")]
    fn exchange_row(
        &mut self,
        id: MassItemId,
        around: Around,
        (at, count): (usize, usize),
        held: &Exchange,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (exchange, number, word) = (held.id, at + 1, around.word());
        let heading = format!("{} exchange {number}", around.capital());
        let prompt = held.prompt.as_ref();
        let asked = prompt.map_or_else(|| self.speaker_of(exchange), |prompt| prompt.speaker);
        let answered = held.response.speaker;
        if !self.editable() {
            let prompt = prompt.map(|prompt| {
                let label = format!("{} (operator only)", prompt_speaker(prompt.speaker));
                shown(label, prompt.text.for_operator().to_owned(), look)
            });
            let label = format!("{} (projected)", response_speaker(answered));
            return look
                .stack()
                .child(look.label(heading))
                .children(prompt)
                .child(shown(label, held.response.text.clone(), look))
                .into_any_element();
        }
        let key = exchange.entity().to_string();
        let row = Row {
            key: key.clone().into(),
            named: format!("{word} exchange {number}"),
            number,
            count,
        };
        let buttons = move_and_remove(
            &row,
            Availability::Available,
            look.environment,
            move |planner: &mut Self, up, window, cx| {
                planner.move_exchange(id, around, exchange, up, window, cx);
            },
            move |planner: &mut Self, window, cx| {
                planner.remove_exchange(id, around, exchange, window, cx);
            },
            cx,
        );
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(look.size(tokens::spacing::RELATED))
            .children(buttons);
        let actions = self.part(
            SharedString::from(format!("reading-actions-{key}")),
            look,
            actions,
            cx,
        );
        let prompt_role = self.role_select(
            id,
            (exchange, RoleOf::Prompt),
            format!("{word}-prompt-role-{number}"),
            format!("{} prompt {number} role", around.capital()),
            PromptSpeaker::ALL.map(prompt_speaker).as_slice(),
            PromptSpeaker::ALL
                .iter()
                .position(|speaker| *speaker == asked),
            look,
            cx,
        );
        let response_role = self.role_select(
            id,
            (exchange, RoleOf::Response),
            format!("{word}-response-role-{number}"),
            format!("{} response {number} role", around.capital()),
            ResponseSpeaker::ALL.map(response_speaker).as_slice(),
            ResponseSpeaker::ALL
                .iter()
                .position(|speaker| *speaker == answered),
            look,
            cx,
        );
        let stored =
            prompt.map_or_else(String::new, |prompt| prompt.text.for_operator().to_owned());
        let asking = self.input(
            Slot::Reading(id, ReadingText::Prompt(exchange)),
            stored,
            format!("{word}-prompt-{number}").into(),
            format!("{} prompt {number} (operator only)", around.capital()),
            look,
            window,
            cx,
        );
        let answering = self.input(
            Slot::Reading(id, ReadingText::Response(exchange)),
            held.response.text.clone(),
            format!("{word}-response-{number}").into(),
            format!("{} response {number} (projected)", around.capital()),
            look,
            window,
            cx,
        );
        let selector = format!("reading-{word}-{number}");
        look.stack()
            .id(SharedString::from(format!("reading-exchange-{key}")))
            .debug_selector(move || selector)
            .role(Role::Group)
            .aria_label(SharedString::from(heading.clone()))
            .p(look.size(tokens::spacing::CONTROL_INSET))
            .rounded(look.size(tokens::radius::CONTROL))
            .border(gpui::px(tokens::border::SEPARATOR))
            .border_color(rgb(look.palette.border))
            .child(look.label(heading))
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
        id: MassItemId,
        of: (ExchangeId, RoleOf),
        key: String,
        label: String,
        names: &[&'static str],
        selected: Option<usize>,
        look: Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self
            .editors
            .roles
            .entry(of)
            .or_insert_with(|| {
                let choices = names.iter().map(|name| Choice::new(*name)).collect();
                SelectionState::new(choices, None, cx)
            })
            .clone();
        if let Some(at) = selected
            && state.selected(cx) != Some(at)
        {
            state.select(at, cx);
        }
        let key = SharedString::from(key);
        let planner = cx.weak_entity();
        let select = Select::new(key.clone(), label, &state, look.environment)
            .on_surface(look.surface())
            .on_select(move |chosen, _, cx| {
                if let Some(at) = chosen {
                    let _ = planner.update(cx, |planner, cx| {
                        planner.choose_speaker(id, of, at, cx);
                    });
                }
            });
        let selector = key.clone();
        let select = div()
            .debug_selector(move || selector.to_string())
            .child(select);
        self.part(key, look, div().flex().child(select), cx)
    }

    /// Who says the prompt or the response of an exchange. `at` is the choice
    /// in its picker.
    fn choose_speaker(
        &mut self,
        id: MassItemId,
        (exchange, of): (ExchangeId, RoleOf),
        at: usize,
        cx: &mut Context<Self>,
    ) {
        let prompt = PromptSpeaker::ALL.get(at).copied();
        let prompt = prompt.filter(|_| of == RoleOf::Prompt);
        let response = ResponseSpeaker::ALL.get(at).copied();
        let response = response.filter(|_| of == RoleOf::Response);
        if let Some(speaker) = prompt {
            self.editors.speakers.insert(exchange, speaker);
        }
        self.change_reading(
            id,
            |reading| {
                let Some(held) = exchange_mut(&mut reading.exchanges, exchange) else {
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

    fn add_exchange(&mut self, id: MassItemId, around: Around, cx: &mut Context<Self>) {
        let exchange = ExchangeId::from_entity(fresh_entity());
        let added = self.change_reading(
            id,
            |reading| {
                around.of(&mut reading.exchanges).push(Exchange {
                    id: exchange,
                    prompt: None,
                    response: Response::default(),
                });
            },
            cx,
        );
        if added {
            let prompt = Slot::Reading(id, ReadingText::Prompt(exchange));
            self.editors.focus_next = Some(prompt);
            cx.notify();
        }
    }

    fn move_exchange(
        &mut self,
        id: MassItemId,
        around: Around,
        exchange: ExchangeId,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut reading) = self.reading(id, cx) else {
            return;
        };
        let list = around.of(&mut reading.exchanges);
        let Some(at) = list.iter().position(|held| held.id == exchange) else {
            return;
        };
        let home = self.panes().middle_focus().clone();
        let Some(to) = step_within(at, up, list.len(), &home, window, cx) else {
            return;
        };
        self.change_reading(
            id,
            |reading| around.of(&mut reading.exchanges).swap(at, to),
            cx,
        );
    }

    /// Removes an exchange; its toast has **Undo**.
    fn remove_exchange(
        &mut self,
        id: MassItemId,
        around: Around,
        exchange: ExchangeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut reading) = self.reading(id, cx) else {
            return;
        };
        let list = around.of(&mut reading.exchanges);
        let Some(at) = list.iter().position(|held| held.id == exchange) else {
            return;
        };
        list.remove(at);
        // Its button goes with it.
        window.focus(&self.panes().middle_focus().clone(), cx);
        let operation =
            move |plans: &mut MassPlans, plan, next| plans.set_reading(plan, next, id, reading);
        let Some(next) = self.after(operation, cx) else {
            return;
        };
        let done = format!("Removed {} exchange {}.", around.word(), at + 1);
        self.commit_undoably(next, done.into(), None, RETRY_BEFORE_CHOICE, cx);
    }
}
