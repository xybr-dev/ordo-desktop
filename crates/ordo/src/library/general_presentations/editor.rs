//! The editor of one General Presentation: its name, purpose, auto-play time and
//! Slides, each Slide beside the words. Everything typed is saved as it is, and
//! nothing here repeats a domain rule beyond saying why a text is not stored.
//!
//! An image Slide is shown in words: it can be timed, moved and removed, and
//! its picture and texts are not edited here.

use std::collections::HashSet;

use domain::{
    identity::PresentationSlideId,
    pagination::{SlideKind, slide_body, slides},
    reusable_content::{PresentationContent, PresentationSlide, SlideContent},
};
use gpui::{
    AnyElement, App, Context, Div, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement, Role, ScrollHandle, SharedString, Styled, Subscription, Window, div, prelude::*,
    px, rgb,
};
use storage::NamedContent;
use ui::{
    environment::UiEnvironment,
    overlay::OverlayHost,
    primitives::{Availability, button::Button, field::Field, text_area::TextArea},
    tokens,
};

use super::seconds;
use crate::{
    edit_session::EditSessionEvent,
    library::{
        binding::{Changes, Input, TextHost, TextSlot, Texts},
        browser::Pane,
        reveal::Reveal,
        saving::Saving,
        slides::{SLIDE_WIDTH, SlideKey, Slides, column, line},
    },
    songs::store::fresh_entity,
    themes::ParishTheme,
};

/// Said under an auto-play time that isn't stored.
const WHOLE_SECONDS: &str = "Type a whole number of seconds, 1 or more.";
/// Said under a number the entry's time can't hold.
const TOO_MANY_SECONDS: &str = "That is more seconds than Ordo can hold.";

/// One text of the entry.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Slot {
    Name,
    Purpose,
    /// The entry's auto-play time.
    Time,
    /// A Slide's own auto-play time; empty means the entry's.
    SlideTime(PresentationSlideId),
    Header(PresentationSlideId),
    Body(PresentationSlideId),
    Footer(PresentationSlideId),
}

type Named = NamedContent<PresentationContent>;

fn held(content: &Named, id: PresentationSlideId) -> Option<&PresentationSlide> {
    content.content.slides.iter().find(|slide| slide.id == id)
}

fn held_mut(content: &mut Named, id: PresentationSlideId) -> Option<&mut PresentationSlide> {
    let slides = &mut content.content.slides;
    slides.iter_mut().find(|slide| slide.id == id)
}

/// Digits only, so that no sign is taken.
fn is_digits(typed: &str) -> bool {
    !typed.is_empty() && typed.bytes().all(|byte| byte.is_ascii_digit())
}

/// A whole number of seconds, at least 1.
fn time(typed: &str) -> Option<u32> {
    let typed = typed.trim();
    let digits = is_digits(typed).then_some(typed)?;
    digits.parse().ok().filter(|seconds| *seconds >= 1)
}

/// Why `typed` is no time.
fn not_a_time(typed: &str) -> &'static str {
    let typed = typed.trim();
    if is_digits(typed) && typed.parse::<u32>().is_err() {
        TOO_MANY_SECONDS
    } else {
        WHOLE_SECONDS
    }
}

/// Blank means none, as storage keeps it.
fn optional(typed: &str) -> Option<String> {
    (!typed.trim().is_empty()).then(|| typed.to_owned())
}

impl Slot {
    /// Stores what was typed, exactly; a name is trimmed, as storage keeps it.
    fn write(self, content: &mut Named, typed: &str) {
        match self {
            Self::Name => content.name = typed.trim().to_owned(),
            Self::Purpose => content.content.purpose = optional(typed),
            Self::Time => {
                if let Some(typed) = time(typed) {
                    content.content.auto_play_seconds = typed;
                }
            }
            Self::SlideTime(id) => {
                if let Some(slide) = held_mut(content, id) {
                    slide.auto_play_seconds = time(typed);
                }
            }
            Self::Header(id) | Self::Body(id) | Self::Footer(id) => {
                let Some(slide) = held_mut(content, id) else {
                    return;
                };
                if let SlideContent::Text {
                    header,
                    body,
                    footer,
                } = &mut slide.content
                {
                    match self {
                        Self::Header(_) => *header = optional(typed),
                        Self::Footer(_) => *footer = optional(typed),
                        _ => typed.clone_into(body),
                    }
                }
            }
        }
    }
}

impl TextSlot<PresentationContent> for Slot {
    fn is_line(self) -> bool {
        !matches!(self, Self::Body(_))
    }

    fn read(self, content: &Named) -> String {
        match self {
            Self::Name => content.name.clone(),
            Self::Purpose => content.content.purpose.clone().unwrap_or_default(),
            Self::Time => content.content.auto_play_seconds.to_string(),
            Self::SlideTime(id) => held(content, id)
                .and_then(|slide| slide.auto_play_seconds)
                .map_or_else(String::new, |time| time.to_string()),
            Self::Header(id) | Self::Body(id) | Self::Footer(id) => {
                match held(content, id).map(|slide| &slide.content) {
                    Some(SlideContent::Text {
                        header,
                        body,
                        footer,
                    }) => match self {
                        Self::Header(_) => header.clone().unwrap_or_default(),
                        Self::Footer(_) => footer.clone().unwrap_or_default(),
                        _ => body.clone(),
                    },
                    _ => String::new(),
                }
            }
        }
    }

    fn refusal(self, typed: &str) -> Option<&'static str> {
        match self {
            Self::Name if typed.trim().is_empty() => Some("An entry needs a name."),
            Self::Time if time(typed).is_none() => Some(not_a_time(typed)),
            Self::SlideTime(_) if !typed.trim().is_empty() && time(typed).is_none() => {
                Some(not_a_time(typed))
            }
            _ => None,
        }
    }

    fn restore(self, content: &mut Named, before: &Named) {
        match self {
            Self::Name => content.name.clone_from(&before.name),
            // A refused time leaves the last one that was stored.
            Self::Time
            | Self::SlideTime(_)
            | Self::Purpose
            | Self::Header(_)
            | Self::Body(_)
            | Self::Footer(_) => {}
        }
    }
}

/// One Slide's place on the page.
#[derive(Clone, Copy)]
struct Place {
    number: usize,
    count: usize,
    entry_time: u32,
}

pub(crate) struct PresentationEditor {
    saving: Saving<PresentationContent>,
    locked: bool,
    texts: Texts<Slot, PresentationContent>,
    changes: Changes<PresentationContent>,
    /// The Slide a new one is added below; the last when none.
    selected: Option<PresentationSlideId>,
    /// The text that takes the keyboard once it is drawn.
    focus_next: Option<Slot>,
    /// The editor's own place for the keyboard, taken when the control that had
    /// it can't keep it, so that Undo and Redo still reach the entry.
    home: FocusHandle,
    reveal: Reveal,
    slides: Slides,
    _theme: Subscription,
    _replaced: Subscription,
}

impl PresentationEditor {
    pub(super) fn new(
        saving: Saving<PresentationContent>,
        locked: bool,
        overlays: OverlayHost,
        cx: &mut Context<Self>,
    ) -> Self {
        let replaced = cx.subscribe(saving.session(), |this: &mut Self, _, event, cx| {
            // Undo and Redo: what is stored is what is shown.
            if matches!(event, EditSessionEvent::ContentReplaced) {
                this.texts.reload();
                cx.notify();
            }
        });
        Self {
            changes: Changes::new(saving.clone(), overlays),
            saving,
            locked,
            texts: Texts::default(),
            selected: None,
            focus_next: None,
            home: cx.focus_handle(),
            reveal: Reveal::default(),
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

    /// A change that is a step of its own, whose toast has **Undo**.
    fn change(
        &mut self,
        done: String,
        apply: impl FnOnce(&mut Named),
        cx: &mut Context<Self>,
    ) -> bool {
        let made = self.changes.make(Some(done), apply, cx);
        cx.notify();
        made
    }

    fn place_of(&self, id: PresentationSlideId, cx: &App) -> Option<usize> {
        let slides = &self.saving.content(cx).content.slides;
        slides.iter().position(|slide| slide.id == id)
    }

    fn select(&mut self, id: PresentationSlideId, cx: &mut Context<Self>) {
        self.selected = Some(id);
        cx.notify();
    }

    /// Adds an empty text Slide below the selected one.
    fn add_text(&mut self, cx: &mut Context<Self>) {
        let slide = super::text_slide();
        let id = PresentationSlideId::from_entity(fresh_entity());
        let count = self.saving.content(cx).content.slides.len();
        let below = self.selected.and_then(|id| self.place_of(id, cx));
        let at = below.map_or(count, |below| below + 1);
        let added = self.change(
            format!("Added Slide {}.", at + 1),
            |content| {
                let slides = &mut content.content.slides;
                let at = at.min(slides.len());
                slides.insert(at, PresentationSlide { id, ..slide });
            },
            cx,
        );
        if added {
            self.selected = Some(id);
            self.focus_next = Some(Slot::Body(id));
        }
    }

    fn move_slide(
        &mut self,
        id: PresentationSlideId,
        up: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = self.saving.content(cx).content.slides.len();
        let Some(at) = self.place_of(id, cx) else {
            return;
        };
        let to = if up { at.checked_sub(1) } else { Some(at + 1) };
        let Some(to) = to.filter(|to| *to < count) else {
            return;
        };
        // At an end, the button just pressed goes dim and drops the keyboard.
        let last = if up { 0 } else { count - 1 };
        if to == last {
            window.focus(&self.home, cx);
        }
        self.selected = Some(id);
        self.change(
            format!("Moved Slide {} to {}.", at + 1, to + 1),
            |content| content.content.slides.swap(at, to),
            cx,
        );
    }

    fn remove_slide(
        &mut self,
        id: PresentationSlideId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.place_of(id, cx) else {
            return;
        };
        // Its button goes with it.
        window.focus(&self.home, cx);
        self.change(
            format!("Removed Slide {}.", at + 1),
            |content| content.content.slides.retain(|slide| slide.id != id),
            cx,
        );
    }

    /// One line of text, with why it is not stored.
    fn line_field(
        &mut self,
        slot: Slot,
        id: SharedString,
        label: String,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = tokens::palette(environment.appearance());
        let (input, reason) = self.bound(slot, window, cx);
        let shown = match &input {
            Input::Line(state) => {
                let shown = Field::new(id.clone(), label, state, environment)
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
        let (part, selector) = (id.clone(), id.clone());
        let field = column(environment, tokens::spacing::RELATED_TIGHT)
            .w_full()
            .debug_selector(move || selector.to_string())
            .children(shown)
            .children(reason.map(|reason| {
                line(reason, palette.warning, environment)
                    .id(SharedString::from(format!("{id}-reason")))
                    .debug_selector(move || format!("{id}-reason"))
                    .role(Role::Alert)
                    .aria_label(reason)
            }));
        self.reveal.part(part, field, cx)
    }

    fn body_area(
        &mut self,
        id: PresentationSlideId,
        number: usize,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (input, _) = self.bound(Slot::Body(id), window, cx);
        let Input::Area(state) = input else {
            return None;
        };
        let key = SharedString::from(format!("reusable-body-{}", id.entity()));
        let label = format!("Slide {number} text");
        let area = TextArea::new(key.clone(), label, &state, environment).rows(2, 8);
        let area = if self.locked {
            area.read_only("Archived")
        } else {
            area
        };
        Some(self.reveal.part(key, area, cx))
    }

    /// The words of a text Slide, or what an image Slide holds.
    fn words(
        &mut self,
        slide: &PresentationSlide,
        number: usize,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = tokens::palette(environment.appearance());
        let id = slide.id;
        let key = id.entity();
        match &slide.content {
            SlideContent::Text { .. } => {
                let header = self.line_field(
                    Slot::Header(id),
                    format!("reusable-header-{key}").into(),
                    format!("Slide {number} header (optional)"),
                    environment,
                    window,
                    cx,
                );
                let body = self.body_area(id, number, environment, window, cx);
                let footer = self.line_field(
                    Slot::Footer(id),
                    format!("reusable-footer-{key}").into(),
                    format!("Slide {number} footer (optional)"),
                    environment,
                    window,
                    cx,
                );
                std::iter::once(header.into_any_element())
                    .chain(body.map(IntoElement::into_any_element))
                    .chain([footer.into_any_element()])
                    .collect()
            }
            SlideContent::Image {
                image,
                header,
                caption,
                description,
            } => {
                let picture = if image.is_some() {
                    line(
                        "Its picture isn\u{2019}t previewed here.",
                        palette.text_muted,
                        environment,
                    )
                } else {
                    line("No picture yet.", palette.warning, environment)
                        .debug_selector(move || format!("reusable-no-picture-{number}"))
                };
                let texts = [
                    ("Header", header),
                    ("Caption", caption),
                    ("Description (never projected)", description),
                ];
                std::iter::once(picture)
                    .chain(texts.into_iter().filter_map(|(label, text)| {
                        let text = text.as_ref()?;
                        Some(div().w_full().child(format!("{label}: {text}")))
                    }))
                    .map(IntoElement::into_any_element)
                    .collect()
            }
        }
    }

    fn card(
        &mut self,
        slide: &PresentationSlide,
        place: Place,
        keys: &[SlideKey],
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let Place {
            number,
            count,
            entry_time,
        } = place;
        let id = slide.id;
        let key = id.entity();
        let selected = self.selected == Some(id);
        let image = matches!(slide.content, SlideContent::Image { .. });
        let kind = if image { "Image" } else { "Text" };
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
            let chosen = if selected { "Selected" } else { "Select" };
            let (weak, select) = button("select", chosen, cx);
            let select = select
                .name(format!("Select Slide {number}"))
                .current(selected)
                .on_activate(move |_, cx| {
                    let _ = weak.update(cx, |this, cx| this.select(id, cx));
                });
            let (weak, up) = button("up", "Move up", cx);
            let up = up
                .name(format!("Move Slide {number} up"))
                .availability(if number == 1 {
                    Availability::Disabled
                } else {
                    Availability::Available
                })
                .on_activate(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.move_slide(id, true, window, cx));
                });
            let (weak, down) = button("down", "Move down", cx);
            let down = down
                .name(format!("Move Slide {number} down"))
                .availability(if number == count {
                    Availability::Disabled
                } else {
                    Availability::Available
                })
                .on_activate(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.move_slide(id, false, window, cx));
                });
            let (weak, remove) = button("remove", "Remove", cx);
            let remove =
                remove
                    .name(format!("Remove Slide {number}"))
                    .on_activate(move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.remove_slide(id, window, cx));
                    });
            div()
                .flex()
                .flex_wrap()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .child(select)
                .child(up)
                .child(down)
                .child(remove)
        });
        let actions = actions.map(|actions| {
            let row = SharedString::from(format!("reusable-actions-{key}"));
            self.reveal.part(row, actions, cx)
        });
        let texts = self.words(slide, number, environment, window, cx);
        let own = self.line_field(
            Slot::SlideTime(id),
            format!("reusable-time-{key}").into(),
            format!("Slide {number} auto-play seconds (optional)"),
            environment,
            window,
            cx,
        );
        let applies = match slide.auto_play_seconds {
            Some(own) => format!("Has its own time, {}.", seconds(own)),
            None => format!("Takes the entry\u{2019}s time, {}.", seconds(entry_time)),
        };
        let words = column(environment, tokens::spacing::RELATED)
            .flex_1()
            .min_w(px(SLIDE_WIDTH))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Slide {number} \u{b7} {kind}")),
            )
            .children(actions)
            .children(texts)
            .child(own)
            .child(
                line(applies, palette.text_muted, environment)
                    .debug_selector(move || format!("reusable-applies-{number}")),
            );
        div()
            .id(SharedString::from(format!("reusable-card-{key}")))
            // The Slide clicked into is the one a new Slide goes below.
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| this.select(id, cx)))
            .debug_selector(move || format!("reusable-card-{number}"))
            .role(Role::Group)
            .aria_label(SharedString::from(format!("Slide {number}")))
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
            .children((!image).then(|| {
                self.slides.pictures(
                    number,
                    keys,
                    "No words yet.",
                    |screen| format!("Screen {screen} of Slide {number}"),
                    environment,
                )
            }))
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

impl TextHost<Slot> for PresentationEditor {
    fn text_changed(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if let Slot::SlideTime(id) | Slot::Header(id) | Slot::Body(id) | Slot::Footer(id) = slot {
            self.selected = Some(id);
        }
        self.texts.typed(
            slot,
            &self.saving,
            move |content, typed| slot.write(content, typed),
            cx,
        );
        cx.notify();
    }

    fn text_left(&mut self, slot: Slot, cx: &mut Context<Self>) {
        self.texts.left(slot, &self.saving, cx);
    }
}

impl Pane for PresentationEditor {
    fn hold_focus(&mut self, window: &mut Window, cx: &mut App) {
        window.focus(&self.home, cx);
    }

    fn closing(&mut self, cx: &mut App) {
        self.changes.dismiss(cx);
    }

    fn render_pane(
        &mut self,
        environment: UiEnvironment,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.reveal.within(scroll);
        let palette = tokens::palette(environment.appearance());
        let content = self.saving.content(cx).content.clone();
        let keys: Vec<Vec<SlideKey>> = content
            .slides
            .iter()
            .map(|slide| match &slide.content {
                SlideContent::Text {
                    header,
                    body,
                    footer,
                } => slides(body)
                    .iter()
                    .map(|part| SlideKey {
                        header: header.clone(),
                        body: slide_body(body, part),
                        footer: footer.clone(),
                    })
                    .collect(),
                SlideContent::Image { .. } => Vec::new(),
            })
            .collect();
        let wanted: HashSet<SlideKey> = keys.iter().flatten().cloned().collect();
        self.slides.request(
            SlideKind::GeneralText,
            &wanted,
            |this: &mut Self| &mut this.slides,
            cx,
        );
        let held: HashSet<PresentationSlideId> =
            content.slides.iter().map(|slide| slide.id).collect();
        self.texts.retain(|slot| match slot {
            Slot::SlideTime(id) | Slot::Header(id) | Slot::Body(id) | Slot::Footer(id) => {
                held.contains(&id)
            }
            Slot::Name | Slot::Purpose | Slot::Time => true,
        });

        let name = self.line_field(
            Slot::Name,
            "reusable-entry-name".into(),
            "Name".to_owned(),
            environment,
            window,
            cx,
        );
        let purpose = self.line_field(
            Slot::Purpose,
            "reusable-purpose".into(),
            "Purpose (optional, never projected)".to_owned(),
            environment,
            window,
            cx,
        );
        let time = self.line_field(
            Slot::Time,
            "reusable-entry-time".into(),
            "Auto-play seconds per Slide".to_owned(),
            environment,
            window,
            cx,
        );
        let count = content.slides.len();
        let cards: Vec<AnyElement> = content
            .slides
            .iter()
            .zip(&keys)
            .enumerate()
            .map(|(at, (slide, keys))| {
                let place = Place {
                    number: at + 1,
                    count,
                    entry_time: content.auto_play_seconds,
                };
                self.card(slide, place, keys, environment, window, cx)
            })
            .collect();
        let add = (!self.locked).then(|| {
            let weak = cx.weak_entity();
            let add = div().flex().child(
                Button::new("reusable-add-slide", "Add text Slide", environment)
                    .on_surface(palette.background)
                    .on_activate(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.add_text(cx));
                    }),
            );
            self.reveal.part("reusable-add-slide-row".into(), add, cx)
        });
        let none = cards.is_empty().then(|| {
            line("No Slides yet.", palette.text_muted, environment)
                .debug_selector(|| "reusable-no-slides".into())
        });
        self.focus_pending(window, cx);
        column(environment, tokens::spacing::GROUP)
            .w_full()
            .track_focus(&self.home)
            .child(name)
            .child(purpose)
            .child(time)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Slides"))
            .children(none)
            .children(cards)
            .children(add)
            .into_any_element()
    }
}
