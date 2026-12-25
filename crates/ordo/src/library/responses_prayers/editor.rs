//! The editor of one Response or prayer: its name, role, language, header and
//! exchanges, each response beside its slides. Everything typed is saved as it
//! is, and nothing here repeats a domain rule beyond saying why a text is not
//! stored.

use std::collections::{HashMap, HashSet};

use domain::{
    identity::ExchangeId,
    pagination::{slide_body, slides},
    private_text::PrivateText,
    projected_header::HeaderChoice,
    reusable_content::{
        Exchange, LiturgicalRole, Prompt, PromptSpeaker, Response, ResponseContent, ResponseSpeaker,
    },
    song_library::languages,
};
use gpui::{
    AnyElement, App, Context, Div, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement, Role, SharedString, Styled, Subscription, Window, div, prelude::*, px, rgb,
};
use storage::NamedContent;
use ui::{
    environment::UiEnvironment,
    overlay::OverlayHost,
    primitives::{
        Availability,
        button::Button,
        field::Field,
        selection::{Choice, Select, SelectionState},
        text_area::TextArea,
    },
    tokens,
};

use super::{
    field, prompt_speaker, response_speaker, role_name,
    slides::{SlideKey, Slides},
};
use crate::{
    canonical_views::live_viewport,
    edit_session::EditSessionEvent,
    library::{
        binding::{Changes, Input, TextHost, TextSlot, Texts},
        browser::Pane,
        saving::Saving,
    },
    songs::store::fresh_entity,
    themes::ParishTheme,
};

/// The width of a slide beside the words, wide enough to read its lines.
const SLIDE_WIDTH: f32 = 240.0;

/// Said under a header that is to be typed and isn't stored.
const TYPE_HEADER: &str = "Type the header, or choose another above.";

/// One text of the entry.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Slot {
    Name,
    Header,
    Prompt(ExchangeId),
    Response(ExchangeId),
}

type Named = NamedContent<ResponseContent>;

fn exchange(content: &Named, id: ExchangeId) -> Option<&Exchange> {
    content.content.exchanges.iter().find(|held| held.id == id)
}

fn exchange_mut(content: &mut Named, id: ExchangeId) -> Option<&mut Exchange> {
    content
        .content
        .exchanges
        .iter_mut()
        .find(|held| held.id == id)
}

impl Slot {
    /// Stores what was typed, exactly; a name is trimmed, as storage keeps it.
    /// A blank prompt is none, said by `speaker` once it has words.
    fn write(self, content: &mut Named, typed: &str, speaker: PromptSpeaker) {
        match self {
            Self::Name => content.name = typed.trim().to_owned(),
            Self::Header => content.content.header = HeaderChoice::Own(typed.to_owned()),
            Self::Prompt(id) => {
                if let Some(held) = exchange_mut(content, id) {
                    held.prompt = (!typed.trim().is_empty()).then(|| Prompt {
                        speaker: held
                            .prompt
                            .as_ref()
                            .map_or(speaker, |prompt| prompt.speaker),
                        text: PrivateText::from(typed),
                    });
                }
            }
            Self::Response(id) => {
                if let Some(held) = exchange_mut(content, id) {
                    held.response.text = typed.to_owned();
                }
            }
        }
    }
}

impl TextSlot<ResponseContent> for Slot {
    fn is_line(self) -> bool {
        matches!(self, Self::Name | Self::Header)
    }

    fn read(self, content: &Named) -> String {
        match self {
            Self::Name => content.name.clone(),
            Self::Header => match &content.content.header {
                HeaderChoice::Own(text) => text.clone(),
                HeaderChoice::Inherit | HeaderChoice::Hide => String::new(),
            },
            Self::Prompt(id) => exchange(content, id)
                .and_then(|held| held.prompt.as_ref())
                .map_or_else(String::new, |prompt| prompt.text.for_operator().to_owned()),
            Self::Response(id) => {
                exchange(content, id).map_or_else(String::new, |held| held.response.text.clone())
            }
        }
    }

    fn refusal(self, typed: &str) -> Option<&'static str> {
        if !typed.trim().is_empty() {
            return None;
        }
        match self {
            Self::Name => Some("An entry needs a name."),
            Self::Header => Some(TYPE_HEADER),
            Self::Prompt(_) | Self::Response(_) => None,
        }
    }

    fn restore(self, content: &mut Named, before: &Named) {
        match self {
            Self::Name => content.name.clone_from(&before.name),
            Self::Header => content.content.header.clone_from(&before.content.header),
            Self::Prompt(_) | Self::Response(_) => {}
        }
    }
}

pub(crate) struct ResponseEditor {
    saving: Saving<ResponseContent>,
    locked: bool,
    texts: Texts<Slot, ResponseContent>,
    changes: Changes<ResponseContent>,
    role: SelectionState,
    language: SelectionState,
    header: SelectionState,
    prompt_roles: HashMap<ExchangeId, SelectionState>,
    response_roles: HashMap<ExchangeId, SelectionState>,
    /// The role chosen for a prompt that has no words yet.
    chosen_roles: HashMap<ExchangeId, PromptSpeaker>,
    /// **Own text** was chosen and nothing is typed yet.
    own_header: bool,
    /// The text that takes the keyboard once it is drawn.
    focus_next: Option<Slot>,
    /// The editor's own place for the keyboard, taken when the control that had
    /// it can't keep it, so that Undo and Redo still reach the entry.
    home: FocusHandle,
    pub(super) slides: Slides,
    _theme: Subscription,
    _replaced: Subscription,
}

fn choices<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<Choice> {
    names
        .into_iter()
        .map(|name| Choice::new(name.to_owned()))
        .collect()
}

fn line(text: impl Into<SharedString>, color: u32, environment: UiEnvironment) -> Div {
    let scale = environment.preferences().scale;
    div()
        .w_full()
        .text_size(px(scale.apply(tokens::typography::META.size)))
        .text_color(rgb(color))
        .child(text.into())
}

fn column(environment: UiEnvironment, spacing: f32) -> Div {
    let scale = environment.preferences().scale;
    div().flex().flex_col().gap(px(scale.apply(spacing)))
}

impl ResponseEditor {
    pub(super) fn new(
        saving: Saving<ResponseContent>,
        locked: bool,
        overlays: OverlayHost,
        cx: &mut Context<Self>,
    ) -> Self {
        let role = SelectionState::new(choices(LiturgicalRole::ALL.map(role_name)), None, cx);
        let language = SelectionState::new(
            choices(languages().iter().map(|language| language.name())),
            None,
            cx,
        );
        let header = SelectionState::new(
            choices(["Mass plan default", "Hidden", "Own text"]),
            None,
            cx,
        );
        let replaced = cx.subscribe(saving.session(), |this: &mut Self, _, event, cx| {
            // Undo and Redo: what is stored is what is shown.
            if matches!(event, EditSessionEvent::ContentReplaced) {
                this.texts.reload();
                this.own_header = false;
                cx.notify();
            }
        });
        Self {
            changes: Changes::new(saving.clone(), overlays),
            saving,
            locked,
            texts: Texts::default(),
            role,
            language,
            header,
            prompt_roles: HashMap::new(),
            response_roles: HashMap::new(),
            chosen_roles: HashMap::new(),
            own_header: false,
            focus_next: None,
            home: cx.focus_handle(),
            slides: Slides::default(),
            _theme: cx.observe_global::<ParishTheme>(|_, cx| cx.notify()),
            _replaced: replaced,
        }
    }

    /// The input of `slot`, once drawn.
    #[cfg(test)]
    pub(crate) fn input_of(&self, slot: Slot) -> Option<Input> {
        self.texts.input(slot)
    }

    /// Why what is typed into `slot` is not stored.
    #[cfg(test)]
    pub(crate) fn reason_of(&self, slot: Slot) -> Option<&'static str> {
        self.texts.reason(slot)
    }

    fn bound(
        &mut self,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Input, Option<&'static str>) {
        let stored = slot.read(self.saving.content(cx));
        self.texts.bind(slot, stored, window, cx)
    }

    /// A change that is a step of its own; with `done` its toast has **Undo**.
    fn change(
        &mut self,
        done: Option<String>,
        apply: impl FnOnce(&mut Named),
        cx: &mut Context<Self>,
    ) -> bool {
        let made = self.changes.make(done, apply, cx);
        cx.notify();
        made
    }

    fn add_exchange(&mut self, cx: &mut Context<Self>) {
        let id = ExchangeId::from_entity(fresh_entity());
        let number = self.saving.content(cx).content.exchanges.len() + 1;
        let added = self.change(
            Some(format!("Added exchange {number}.")),
            |content| {
                content.content.exchanges.push(Exchange {
                    id,
                    prompt: None,
                    response: Response::default(),
                });
            },
            cx,
        );
        if added {
            self.focus_next = Some(Slot::Prompt(id));
        }
    }

    fn move_exchange(
        &mut self,
        id: ExchangeId,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let exchanges = &self.saving.content(cx).content.exchanges;
        let Some(at) = exchanges.iter().position(|held| held.id == id) else {
            return;
        };
        let to = if up { at.checked_sub(1) } else { Some(at + 1) };
        let Some(to) = to.filter(|to| *to < exchanges.len()) else {
            return;
        };
        // At an end, the button just pressed goes dim and drops the keyboard.
        let last = if up { 0 } else { exchanges.len() - 1 };
        if to == last {
            window.focus(&self.home, cx);
        }
        let done = format!("Moved exchange {} to {}.", at + 1, to + 1);
        self.change(
            Some(done),
            |content| content.content.exchanges.swap(at, to),
            cx,
        );
    }

    fn remove_exchange(&mut self, id: ExchangeId, window: &mut Window, cx: &mut Context<Self>) {
        let exchanges = &self.saving.content(cx).content.exchanges;
        let Some(at) = exchanges.iter().position(|held| held.id == id) else {
            return;
        };
        if exchanges.len() < 2 {
            return;
        }
        // Its button goes with it.
        window.focus(&self.home, cx);
        self.change(
            Some(format!("Removed exchange {}.", at + 1)),
            |content| content.content.exchanges.retain(|held| held.id != id),
            cx,
        );
    }

    fn choose_role(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(role) = LiturgicalRole::ALL.get(at).copied() {
            self.change(None, |content| content.content.role = role, cx);
        }
    }

    fn choose_language(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(language) = languages().get(at) {
            let name = language.name().to_owned();
            self.change(None, |content| content.content.language = name, cx);
        }
    }

    /// **Own text** stores nothing until it has words.
    fn choose_header(&mut self, at: usize, cx: &mut Context<Self>) {
        self.own_header = at == 2;
        let header = match at {
            0 => HeaderChoice::Inherit,
            1 => HeaderChoice::Hide,
            _ => {
                self.focus_next = Some(Slot::Header);
                cx.notify();
                return;
            }
        };
        self.change(None, |content| content.content.header = header, cx);
        cx.notify();
    }

    fn choose_prompt_role(&mut self, id: ExchangeId, at: usize, cx: &mut Context<Self>) {
        let Some(speaker) = PromptSpeaker::ALL.get(at).copied() else {
            return;
        };
        self.chosen_roles.insert(id, speaker);
        self.change(
            None,
            |content| {
                if let Some(prompt) =
                    exchange_mut(content, id).and_then(|held| held.prompt.as_mut())
                {
                    prompt.speaker = speaker;
                }
            },
            cx,
        );
    }

    fn choose_response_role(&mut self, id: ExchangeId, at: usize, cx: &mut Context<Self>) {
        let Some(speaker) = ResponseSpeaker::ALL.get(at).copied() else {
            return;
        };
        self.change(
            None,
            |content| {
                if let Some(held) = exchange_mut(content, id) {
                    held.response.speaker = speaker;
                }
            },
            cx,
        );
    }

    /// A selector showing `selected`, or its value in words when locked.
    #[allow(
        clippy::too_many_arguments,
        reason = "one selector's whole description"
    )]
    fn select(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        state: &SelectionState,
        selected: usize,
        value: &str,
        environment: UiEnvironment,
        choose: impl Fn(&mut Self, usize, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, label) = (id.into(), label.into());
        if self.locked {
            let shown = div().child(SharedString::from(value.to_owned()));
            return field(label, shown, environment).into_any_element();
        }
        if state.selected(cx) != Some(selected) {
            state.select(selected, cx);
        }
        let weak = cx.weak_entity();
        let selector = id.clone();
        div()
            .debug_selector(move || selector.to_string())
            .child(
                Select::new(id, label, state, environment).on_select(move |chosen, _, cx| {
                    if let Some(at) = chosen {
                        let _ = weak.update(cx, |this, cx| choose(this, at, cx));
                    }
                }),
            )
            .into_any_element()
    }

    /// One line of text, with why it is not stored.
    fn line_field(
        &mut self,
        slot: Slot,
        id: &'static str,
        label: &'static str,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = tokens::palette(environment.appearance());
        let (input, reason) = self.bound(slot, window, cx);
        let unstored = slot == Slot::Header
            && !matches!(self.saving.content(cx).content.header, HeaderChoice::Own(_));
        let reason = reason.or_else(|| unstored.then_some(TYPE_HEADER));
        let shown = match &input {
            Input::Line(state) => {
                let shown = Field::new(id, label, state, environment)
                    .fill()
                    .joins_pasted_lines();
                Some(if self.locked {
                    shown.read_only("Archived")
                } else {
                    shown
                })
            }
            Input::Area(_) => None,
        };
        column(environment, tokens::spacing::RELATED_TIGHT)
            .w_full()
            .debug_selector(move || id.into())
            .children(shown)
            .children(reason.map(|reason| {
                line(reason, palette.warning, environment)
                    .id(SharedString::from(format!("{id}-reason")))
                    .debug_selector(move || format!("{id}-reason"))
                    .role(Role::Alert)
                    .aria_label(reason)
            }))
    }

    fn area(
        &mut self,
        slot: Slot,
        id: SharedString,
        label: String,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<TextArea> {
        let (input, _) = self.bound(slot, window, cx);
        let Input::Area(state) = input else {
            return None;
        };
        let area = TextArea::new(id, label, &state, environment).rows(2, 8);
        Some(if self.locked {
            area.read_only("Archived")
        } else {
            area
        })
    }

    /// The slides of one exchange's response, or why there is none.
    fn pictures(&self, number: usize, keys: &[SlideKey], environment: UiEnvironment) -> Div {
        let palette = tokens::palette(environment.appearance());
        let shown = column(environment, tokens::spacing::RELATED).w(px(SLIDE_WIDTH));
        if keys.is_empty() {
            return shown.child(line("No response yet.", palette.text_muted, environment));
        }
        shown.children(keys.iter().enumerate().map(|(at, key)| {
            let slide = at + 1;
            let drawn = self.slides.get(key);
            let trouble = drawn.and_then(|drawn| drawn.trouble.clone());
            let picture = match drawn.and_then(|drawn| drawn.frame.clone()) {
                Some(frame) => live_viewport(Some(frame), None, SLIDE_WIDTH, None, environment),
                None => div()
                    .w(px(SLIDE_WIDTH))
                    .h(px(SLIDE_WIDTH * 9.0 / 16.0))
                    .rounded(px(tokens::radius::SLIDE_VIEWPORT))
                    .bg(rgb(palette.surface_secondary))
                    .into_any_element(),
            };
            let name = std::iter::once(format!("Slide {slide} of exchange {number}: {}", key.1))
                .chain(trouble.clone())
                .collect::<Vec<_>>()
                .join(". ");
            column(environment, tokens::spacing::RELATED_TIGHT)
                .id(("reusable-slide", number * 1000 + slide))
                .debug_selector(move || format!("reusable-slide-{number}-{slide}"))
                .role(Role::Image)
                .aria_label(SharedString::from(name))
                .child(picture)
                .children(trouble.map(|trouble| {
                    line(trouble, palette.warning, environment)
                        .debug_selector(move || format!("reusable-trouble-{number}-{slide}"))
                }))
        }))
    }

    #[allow(clippy::too_many_arguments, reason = "one exchange's place and frame")]
    fn card(
        &mut self,
        at: usize,
        count: usize,
        held: &Exchange,
        keys: &[SlideKey],
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let (id, number) = (held.id, at + 1);
        let key = id.entity().to_string();
        let asked = held
            .prompt
            .as_ref()
            .map(|prompt| prompt.speaker)
            .or_else(|| self.chosen_roles.get(&id).copied())
            .unwrap_or_default();
        let answered = held.response.speaker;
        let prompt_state = self
            .prompt_roles
            .entry(id)
            .or_insert_with(|| {
                SelectionState::new(choices(PromptSpeaker::ALL.map(prompt_speaker)), None, cx)
            })
            .clone();
        let response_state = self
            .response_roles
            .entry(id)
            .or_insert_with(|| {
                SelectionState::new(
                    choices(ResponseSpeaker::ALL.map(response_speaker)),
                    None,
                    cx,
                )
            })
            .clone();
        let prompt_role = self.select(
            format!("reusable-prompt-role-{key}"),
            format!("Prompt {number} role"),
            &prompt_state,
            PromptSpeaker::ALL
                .iter()
                .position(|speaker| *speaker == asked)
                .unwrap_or(0),
            prompt_speaker(asked),
            environment,
            move |this, chosen, cx| this.choose_prompt_role(id, chosen, cx),
            cx,
        );
        let response_role = self.select(
            format!("reusable-response-role-{key}"),
            format!("Response {number} role"),
            &response_state,
            ResponseSpeaker::ALL
                .iter()
                .position(|speaker| *speaker == answered)
                .unwrap_or(0),
            response_speaker(answered),
            environment,
            move |this, chosen, cx| this.choose_response_role(id, chosen, cx),
            cx,
        );
        let prompt = self.area(
            Slot::Prompt(id),
            format!("reusable-prompt-{key}").into(),
            format!("Prompt {number} (operator only)"),
            environment,
            window,
            cx,
        );
        let response = self.area(
            Slot::Response(id),
            format!("reusable-response-{key}").into(),
            format!("Response {number} (projected)"),
            environment,
            window,
            cx,
        );
        let actions = (!self.locked).then(|| {
            let button = |verb: &str, label: &'static str, cx: &mut Context<Self>| {
                let weak = cx.weak_entity();
                let button = Button::new(
                    SharedString::from(format!("reusable-{verb}-{key}")),
                    label,
                    environment,
                )
                .on_surface(palette.background);
                (weak, button)
            };
            let (weak, up) = button("up", "Move up", cx);
            let up = up
                .name(format!("Move exchange {number} up"))
                .availability(if at == 0 {
                    Availability::Disabled
                } else {
                    Availability::Available
                })
                .on_activate(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.move_exchange(id, true, window, cx));
                });
            let (weak, down) = button("down", "Move down", cx);
            let down = down
                .name(format!("Move exchange {number} down"))
                .availability(if number == count {
                    Availability::Disabled
                } else {
                    Availability::Available
                })
                .on_activate(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.move_exchange(id, false, window, cx));
                });
            let (weak, remove) = button("remove", "Remove", cx);
            let remove = remove
                .name(format!("Remove exchange {number}"))
                .availability(if count < 2 {
                    Availability::unavailable("The last exchange can\u{2019}t be removed.")
                } else {
                    Availability::Available
                })
                .on_activate(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.remove_exchange(id, window, cx));
                });
            div()
                .flex()
                .flex_wrap()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .child(up)
                .child(down)
                .child(remove)
        });
        let words = column(environment, tokens::spacing::RELATED)
            .flex_1()
            .min_w(px(SLIDE_WIDTH))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Exchange {number}")),
            )
            .children(actions)
            .child(prompt_role)
            .children(prompt)
            .child(response_role)
            .children(response);
        div()
            .id(SharedString::from(format!("reusable-exchange-{key}")))
            .debug_selector(move || format!("reusable-exchange-{number}"))
            .role(Role::Group)
            .aria_label(SharedString::from(format!("Exchange {number}")))
            .flex()
            .flex_wrap()
            .items_start()
            .w_full()
            .gap(px(scale.apply(tokens::spacing::GROUP)))
            .p(px(scale.apply(tokens::spacing::CONTROL_INSET)))
            .rounded(px(scale.apply(tokens::radius::CONTROL)))
            .border(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .child(words)
            .child(self.pictures(number, keys, environment))
            .into_any_element()
    }

    fn focus_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slot) = self.focus_next else {
            return;
        };
        let Some(input) = self.texts.input(slot) else {
            return;
        };
        self.focus_next = None;
        // Drawn by this very frame, so focus moves after it.
        window
            .spawn(cx, async move |cx| {
                cx.update(|window, cx| input.focus(window, cx)).ok();
            })
            .detach();
    }
}

impl TextHost<Slot> for ResponseEditor {
    fn text_changed(&mut self, slot: Slot, cx: &mut Context<Self>) {
        let mut speaker = PromptSpeaker::default();
        if let Slot::Prompt(id) = slot {
            // Clearing the words drops the prompt; who said it is kept here.
            let stored = exchange(self.saving.content(cx), id);
            if let Some(prompt) = stored.and_then(|held| held.prompt.as_ref()) {
                self.chosen_roles.insert(id, prompt.speaker);
            }
            speaker = self.chosen_roles.get(&id).copied().unwrap_or_default();
        }
        self.texts.typed(
            slot,
            &self.saving,
            move |content, typed| slot.write(content, typed, speaker),
            cx,
        );
        cx.notify();
    }

    fn text_left(&mut self, slot: Slot, cx: &mut Context<Self>) {
        self.texts.left(slot, &self.saving, cx);
    }
}

impl Pane for ResponseEditor {
    fn hold_focus(&mut self, window: &mut Window, cx: &mut App) {
        window.focus(&self.home, cx);
    }

    fn closing(&mut self, cx: &mut App) {
        self.changes.dismiss(cx);
    }

    fn render_pane(
        &mut self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let content = self.saving.content(cx).content.clone();
        let header = match &content.header {
            HeaderChoice::Own(text) => Some(text.clone()),
            HeaderChoice::Inherit | HeaderChoice::Hide => None,
        };
        let keys: Vec<Vec<SlideKey>> = content
            .exchanges
            .iter()
            .map(|held| {
                let text = &held.response.text;
                slides(text)
                    .iter()
                    .map(|slide| (header.clone(), slide_body(text, slide)))
                    .collect()
            })
            .collect();
        let wanted: HashSet<SlideKey> = keys.iter().flatten().cloned().collect();
        self.slides.request(&wanted, cx);
        let held: HashSet<ExchangeId> = content.exchanges.iter().map(|held| held.id).collect();
        // A header that is not on screen is loaded afresh when it next is.
        let header_shown = self.own_header || header.is_some();
        self.texts.retain(|slot| match slot {
            Slot::Prompt(id) | Slot::Response(id) => held.contains(&id),
            Slot::Header => header_shown,
            Slot::Name => true,
        });

        let name = self.line_field(
            Slot::Name,
            "reusable-entry-name",
            "Name",
            environment,
            window,
            cx,
        );
        let (role_state, language_state, header_state) = (
            self.role.clone(),
            self.language.clone(),
            self.header.clone(),
        );
        let role = self.select(
            "reusable-role",
            "Liturgical role",
            &role_state,
            LiturgicalRole::ALL
                .iter()
                .position(|role| *role == content.role)
                .unwrap_or(0),
            role_name(content.role),
            environment,
            |this, at, cx| this.choose_role(at, cx),
            cx,
        );
        let language = self.select(
            "reusable-language",
            "Language",
            &language_state,
            languages()
                .iter()
                .position(|language| language.name() == content.language)
                .unwrap_or(0),
            &content.language,
            environment,
            |this, at, cx| this.choose_language(at, cx),
            cx,
        );
        let (choice, said) = match &content.header {
            _ if self.own_header => (2, "Own text"),
            HeaderChoice::Inherit => (0, "Mass plan default"),
            HeaderChoice::Hide => (1, "Hidden"),
            HeaderChoice::Own(_) => (2, "Own text"),
        };
        let header_choice = self.select(
            "reusable-header",
            "Response header",
            &header_state,
            choice,
            said,
            environment,
            |this, at, cx| this.choose_header(at, cx),
            cx,
        );
        let own = (choice == 2).then(|| {
            self.line_field(
                Slot::Header,
                "reusable-header-text",
                "Header text",
                environment,
                window,
                cx,
            )
        });
        let unsaid = (choice == 0).then(|| {
            line(
                "Each Mass plan has its own header, so these slides show none.",
                palette.text_muted,
                environment,
            )
            .debug_selector(|| "reusable-header-unsaid".into())
        });
        let count = content.exchanges.len();
        let cards: Vec<AnyElement> = content
            .exchanges
            .iter()
            .zip(&keys)
            .enumerate()
            .map(|(at, (held, keys))| self.card(at, count, held, keys, environment, window, cx))
            .collect();
        let add = (!self.locked).then(|| {
            let weak = cx.weak_entity();
            div().flex().child(
                Button::new("reusable-add-exchange", "Add exchange", environment)
                    .on_surface(palette.background)
                    .on_activate(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.add_exchange(cx));
                    }),
            )
        });
        self.focus_pending(window, cx);
        column(environment, tokens::spacing::GROUP)
            .w_full()
            .track_focus(&self.home)
            .child(name)
            .child(role)
            .child(language)
            .child(header_choice)
            .children(own)
            .children(unsaid)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Exchanges"))
            .children(cards)
            .children(add)
            .into_any_element()
    }
}
