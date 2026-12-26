//! The editor of one General Presentation: its name, purpose, auto-play time and
//! Slides, each Slide beside the words. Everything typed is saved as it is, and
//! nothing here repeats a domain rule beyond saying why a text is not stored.

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use domain::{
    identity::{ManagedAssetId, PresentationSlideId},
    pagination::SlideKind,
    reusable_content::{PresentationContent, PresentationSlide, SlideContent},
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement, Role, ScrollHandle, SharedString, Styled,
    Subscription, Task, Window, div, prelude::*, px, rgb,
};
use storage::NamedContent;
use ui::{
    environment::UiEnvironment,
    overlay::{OverlayHost, Toast},
    primitives::{Availability, button::Button, field::Field, text_area::TextArea},
    tokens,
};

use super::{
    pictures::{self, Pictures, Shown},
    seconds,
};
use crate::{
    edit_session::{EditSessionEvent, SaveState},
    history::Presenting,
    library::{
        binding::{Changes, Input, InputSlot, TextHost, TextSlot, Texts},
        browser::Pane,
        reveal::Reveal,
        rows::{MoveFocus, Row, focus_once_drawn, move_and_remove, step_within},
        saving::Saving,
        slides::{SLIDE_WIDTH, SlideKey, Slides, column, line, presentation_keys},
    },
    themes::{
        ParishTheme,
        editor::picture::{self, PickedFile},
    },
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
    Caption(PresentationSlideId),
    Description(PresentationSlideId),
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

/// The texts of `slide` in the order its card shows them: each with the part
/// that keys its field and what it is called.
pub(crate) fn slide_texts(slide: &PresentationSlide) -> [(Slot, &'static str, &'static str); 3] {
    let id = slide.id;
    let header = (Slot::Header(id), "header", "header (optional)");
    match slide.content {
        SlideContent::Text { .. } => [
            header,
            (Slot::Body(id), "body", "text"),
            (Slot::Footer(id), "footer", "footer (optional)"),
        ],
        SlideContent::Image { .. } => [
            header,
            (Slot::Caption(id), "caption", "caption (optional)"),
            (
                Slot::Description(id),
                "description",
                "description (never projected)",
            ),
        ],
    }
}

impl Slot {
    /// The Slide this is a text of, unless it is the entry's own.
    pub(crate) fn slide(self) -> Option<PresentationSlideId> {
        match self {
            Self::Name | Self::Purpose | Self::Time => None,
            Self::SlideTime(id)
            | Self::Header(id)
            | Self::Body(id)
            | Self::Footer(id)
            | Self::Caption(id)
            | Self::Description(id) => Some(id),
        }
    }

    /// What `slide` holds of this text; empty when it has none.
    pub(crate) fn of_slide(self, slide: &PresentationSlide) -> String {
        let text = match (self, &slide.content) {
            (Self::SlideTime(_), _) => {
                let time = slide.auto_play_seconds;
                return time.map_or_else(String::new, |time| time.to_string());
            }
            (
                Self::Header(_),
                SlideContent::Text { header, .. } | SlideContent::Image { header, .. },
            ) => header.as_ref(),
            (Self::Body(_), SlideContent::Text { body, .. }) => Some(body),
            (Self::Footer(_), SlideContent::Text { footer, .. }) => footer.as_ref(),
            (Self::Caption(_), SlideContent::Image { caption, .. }) => caption.as_ref(),
            (Self::Description(_), SlideContent::Image { description, .. }) => description.as_ref(),
            _ => None,
        };
        text.cloned().unwrap_or_default()
    }

    /// Stores what was typed, exactly; a name is trimmed, as storage keeps it.
    pub(crate) fn write(self, content: &mut Named, typed: &str) {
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
            Self::Header(id)
            | Self::Body(id)
            | Self::Footer(id)
            | Self::Caption(id)
            | Self::Description(id) => {
                let Some(slide) = held_mut(content, id) else {
                    return;
                };
                match (self, &mut slide.content) {
                    (
                        Self::Header(_),
                        SlideContent::Text { header, .. } | SlideContent::Image { header, .. },
                    ) => *header = optional(typed),
                    (Self::Body(_), SlideContent::Text { body, .. }) => typed.clone_into(body),
                    (Self::Footer(_), SlideContent::Text { footer, .. }) => {
                        *footer = optional(typed);
                    }
                    (Self::Caption(_), SlideContent::Image { caption, .. }) => {
                        *caption = optional(typed);
                    }
                    (Self::Description(_), SlideContent::Image { description, .. }) => {
                        *description = optional(typed);
                    }
                    _ => {}
                }
            }
        }
    }
}

impl InputSlot for Slot {
    fn is_line(self) -> bool {
        !matches!(self, Self::Body(_))
    }
}

impl TextSlot<PresentationContent> for Slot {
    fn read(self, content: &Named) -> String {
        match self {
            Self::Name => content.name.clone(),
            Self::Purpose => content.content.purpose.clone().unwrap_or_default(),
            Self::Time => content.content.auto_play_seconds.to_string(),
            Self::SlideTime(id)
            | Self::Header(id)
            | Self::Body(id)
            | Self::Footer(id)
            | Self::Caption(id)
            | Self::Description(id) => {
                held(content, id).map_or_else(String::new, |slide| self.of_slide(slide))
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
            | Self::Footer(_)
            | Self::Caption(_)
            | Self::Description(_) => {}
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
    moves: MoveFocus,
    slides: Slides,
    pictures: Pictures,
    shown: Shown,
    /// The image Slides last painted inside the pane.
    on_screen: Rc<RefCell<HashSet<PresentationSlideId>>>,
    /// The file dialog or the reading of its answer.
    choosing: Option<Task<()>>,
    /// The Slide whose chosen file is being read.
    reading: Option<PresentationSlideId>,
    /// Why the file chosen for a Slide was not taken.
    refusal: Option<(PresentationSlideId, SharedString)>,
    overlays: OverlayHost,
    _theme: Subscription,
    _replaced: Subscription,
    _released: Subscription,
}

impl PresentationEditor {
    pub(super) fn new(
        saving: Saving<PresentationContent>,
        pictures: Pictures,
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
        let released = cx.on_release(|this: &mut Self, cx| this.shown.release(cx));
        Self {
            changes: Changes::new(saving.clone(), overlays.clone()),
            pictures,
            shown: Shown::default(),
            on_screen: Rc::default(),
            choosing: None,
            reading: None,
            refusal: None,
            overlays,
            _released: released,
            saving,
            locked,
            texts: Texts::default(),
            selected: None,
            focus_next: None,
            home: cx.focus_handle(),
            reveal: Reveal::default(),
            moves: MoveFocus::default(),
            slides: Slides::default(),
            _theme: cx.observe_global::<ParishTheme>(|_, cx| cx.notify()),
            _replaced: replaced,
        }
    }

    pub(super) fn shown_mut(&mut self) -> &mut Shown {
        &mut self.shown
    }

    /// How many pictures are held decoded.
    #[cfg(test)]
    pub(crate) fn decoded_pictures(&self) -> usize {
        self.shown.decoded()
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

    /// Adds `slide` below the selected one and gives `focus` the keyboard.
    fn add_slide(
        &mut self,
        slide: PresentationSlide,
        focus: fn(PresentationSlideId) -> Slot,
        cx: &mut Context<Self>,
    ) {
        let id = slide.id;
        let count = self.saving.content(cx).content.slides.len();
        let below = self.selected.and_then(|id| self.place_of(id, cx));
        let at = below.map_or(count, |below| below + 1);
        let added = self.change(
            format!("Added Slide {}.", at + 1),
            |content| {
                let slides = &mut content.content.slides;
                let at = at.min(slides.len());
                slides.insert(at, slide);
            },
            cx,
        );
        if added {
            self.selected = Some(id);
            self.focus_next = Some(focus(id));
        }
    }

    fn move_slide(&mut self, id: PresentationSlideId, up: bool, cx: &mut Context<Self>) -> bool {
        let count = self.saving.content(cx).content.slides.len();
        let Some(at) = self.place_of(id, cx) else {
            return false;
        };
        let Some(to) = step_within(at, up, count) else {
            return false;
        };
        self.selected = Some(id);
        self.change(
            format!("Moved Slide {} to {}.", at + 1, to + 1),
            |content| content.content.slides.swap(at, to),
            cx,
        )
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

    /// Asks for a picture for `id` and reads it off the GPUI thread. Only one
    /// is chosen at a time, and none while the last one is not stored.
    fn choose_picture(&mut self, id: PresentationSlideId, cx: &mut Context<Self>) {
        if self.locked || self.choosing.is_some() {
            return;
        }
        if let Some(refused) = self.saving.held_back(cx) {
            self.overlays.notify(Toast::failure(refused), cx);
            return;
        }
        if self
            .pictures
            .storing(&self.saving.content(cx).content)
            .is_some()
        {
            return;
        }
        self.refusal = None;
        let answer = self.pictures.picker().pick_picture(cx);
        self.choosing = Some(cx.spawn(async move |this, cx| {
            let path = answer.await.and_then(|paths| paths.into_iter().next());
            let read = match path {
                Some(path) => {
                    let _ = this.update(cx, |this, cx| {
                        this.reading = Some(id);
                        cx.notify();
                    });
                    Some(
                        cx.background_spawn(async move {
                            picture::read(&path)
                                .map_err(|refusal| refusal.message(&picture::file_name(&path)))
                        })
                        .await,
                    )
                }
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                this.choosing = None;
                this.reading = None;
                // Nothing changes under a presentation.
                if !cx.has_global::<Presenting>() {
                    match read {
                        Some(Ok(file)) => this.put_picture(id, file, cx),
                        Some(Err(refusal)) => {
                            this.overlays.announce_status(refusal.clone(), cx);
                            this.refusal = Some((id, refusal.into()));
                        }
                        None => {}
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn put_picture(&mut self, id: PresentationSlideId, file: PickedFile, cx: &mut Context<Self>) {
        let Some(at) = self.place_of(id, cx) else {
            return;
        };
        let chosen = self.pictures.choose(file, cx.background_executor().clone());
        let made = self.change(
            format!("Chose a picture for Slide {}.", at + 1),
            |content| {
                if let Some(slide) = held_mut(content, id)
                    && let SlideContent::Image { image, .. } = &mut slide.content
                {
                    *image = Some(chosen);
                }
            },
            cx,
        );
        if !made {
            self.pictures.forget(chosen);
        }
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
        let id = slide.id;
        let key = id.entity();
        let mut parts: Vec<AnyElement> = Vec::new();
        if let SlideContent::Image { image, .. } = &slide.content {
            parts.extend(self.picture_state(id, *image, number, environment, cx));
        }
        for (slot, part, what) in slide_texts(slide) {
            if matches!(slot, Slot::Body(_)) {
                let body = self.body_area(id, number, environment, window, cx);
                parts.extend(body.map(IntoElement::into_any_element));
                continue;
            }
            let field = format!("reusable-{part}-{key}").into();
            let label = format!("Slide {number} {what}");
            let field = self.line_field(slot, field, label, environment, window, cx);
            parts.push(field.into_any_element());
        }
        parts
    }

    /// What an image Slide's picture is doing, and the button that chooses it.
    fn picture_state(
        &mut self,
        id: PresentationSlideId,
        image: Option<ManagedAssetId>,
        number: usize,
        environment: UiEnvironment,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = tokens::palette(environment.appearance());
        let said = |said: &'static str, color: u32, selector: &'static str| {
            line(said, color, environment)
                .debug_selector(move || format!("reusable-{selector}-{number}"))
                .into_any_element()
        };
        let none = image
            .is_none()
            .then(|| said("No picture yet.", palette.warning, "no-picture"));
        let reading = (self.reading == Some(id))
            .then(|| said("Reading the picture\u{2026}", palette.text_muted, "reading"));
        let pending = self.pictures.storing(&self.saving.content(cx).content) == Some(id);
        let storing = pending.then(|| {
            if self.saving.state(cx) == SaveState::CouldntSave {
                said(
                    "The picture couldn\u{2019}t be saved.",
                    palette.warning,
                    "unstored",
                )
            } else {
                said("Storing the picture\u{2026}", palette.text_muted, "storing")
            }
        });
        let choose = (!self.locked).then(|| {
            let (label, name) = if image.is_some() {
                (
                    "Replace picture",
                    format!("Replace the picture of Slide {number}"),
                )
            } else {
                (
                    "Choose picture",
                    format!("Choose a picture for Slide {number}"),
                )
            };
            let key = SharedString::from(format!("reusable-picture-{}", id.entity()));
            let weak = cx.weak_entity();
            let button = div().flex().child(
                Button::new(key.clone(), label, environment)
                    .on_surface(palette.background)
                    .name(name)
                    .on_activate(move |_, cx| {
                        let _ = weak.update(cx, |this, cx| this.choose_picture(id, cx));
                    }),
            );
            self.reveal.part(key, button, cx).into_any_element()
        });
        let refusal = self.refusal.as_ref().filter(|(slide, _)| *slide == id);
        let refusal = refusal.map(|(_, why)| {
            line(why.clone(), palette.warning, environment)
                .id(("reusable-refusal", number))
                .debug_selector(move || format!("reusable-refusal-{number}"))
                .role(Role::Alert)
                .aria_label(why.clone())
                .into_any_element()
        });
        [none, reading, storing, choose, refusal]
            .into_iter()
            .flatten()
            .collect()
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
        let (image, asset) = match slide.content {
            SlideContent::Image { image, .. } => (true, image),
            SlideContent::Text { .. } => (false, None),
        };
        let kind = if image { "Image" } else { "Text" };
        let inside = self.on_screen.borrow().contains(&id);
        let boxed = asset.map(|asset| self.shown.picture_box(inside, asset, number, environment));
        let watch = asset.map(|_| pictures::watch(&self.on_screen, id, cx));
        let empty = if image {
            "No picture to show."
        } else {
            "No words yet."
        };
        let actions = (!self.locked).then(|| {
            let weak = cx.weak_entity();
            let select = Button::new(
                SharedString::from(format!("reusable-select-{key}")),
                if selected { "Selected" } else { "Select" },
                environment,
            )
            .on_surface(palette.background)
            .name(format!("Select Slide {number}"))
            .current(selected)
            .on_activate(move |_, cx| {
                let _ = weak.update(cx, |this, cx| this.select(id, cx));
            });
            let row = Row {
                key: key.to_string().into(),
                named: format!("Slide {number}"),
                number,
                count,
            };
            let buttons = move_and_remove(
                &row,
                &mut self.moves,
                Availability::Available,
                environment,
                move |this: &mut Self, up, _, cx| this.move_slide(id, up, cx),
                move |this: &mut Self, window, cx| this.remove_slide(id, window, cx),
                cx,
            );
            div()
                .flex()
                .flex_wrap()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .child(select)
                .children(buttons)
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
            .relative()
            .w_full()
            .gap(px(scale.apply(tokens::spacing::GROUP)))
            .p(px(scale.apply(tokens::spacing::CONTROL_INSET)))
            .rounded(px(scale.apply(tokens::radius::CONTROL)))
            .border(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border))
            .child(words)
            .child(self.slides.pictures(
                number,
                keys,
                empty,
                |screen| format!("Screen {screen} of Slide {number}"),
                boxed,
                environment,
            ))
            .children(watch)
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
        focus_once_drawn(input, window, cx);
    }
}

impl TextHost<Slot> for PresentationEditor {
    fn text_changed(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if let Slot::SlideTime(id)
        | Slot::Header(id)
        | Slot::Body(id)
        | Slot::Footer(id)
        | Slot::Caption(id)
        | Slot::Description(id) = slot
        {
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

/// The words of a Slide that are changed to make it fit.
pub(crate) fn words_of(slide: &PresentationSlide) -> Slot {
    match slide.content {
        SlideContent::Text { .. } => Slot::Body(slide.id),
        SlideContent::Image { .. } => Slot::Caption(slide.id),
    }
}

impl Pane for PresentationEditor {
    type Words = Slot;

    fn focus_words(&mut self, words: Slot, cx: &App) -> bool {
        let content = self.saving.content(cx);
        let found = !self.locked
            && match words {
                Slot::Name | Slot::Purpose | Slot::Time => true,
                Slot::SlideTime(id) | Slot::Header(id) => held(content, id).is_some(),
                Slot::Body(id) | Slot::Footer(id) => held(content, id)
                    .is_some_and(|slide| matches!(slide.content, SlideContent::Text { .. })),
                Slot::Caption(id) | Slot::Description(id) => held(content, id)
                    .is_some_and(|slide| matches!(slide.content, SlideContent::Image { .. })),
            };
        if found {
            self.focus_next = Some(words);
        }
        found
    }

    fn hold_focus(&mut self, window: &mut Window, cx: &mut App) {
        window.focus(&self.home, cx);
    }

    fn closing(&mut self, cx: &mut App) {
        self.choosing = None;
        self.reading = None;
        self.changes.dismiss(cx);
    }

    fn save_without_label(&self) -> Option<&'static str> {
        self.pictures
            .has_pending()
            .then_some("Save without the picture")
    }

    fn save_without(&mut self, cx: &mut Context<Self>) {
        let pictures = self.pictures.clone();
        self.saving.retry_without(
            move |content, committed| {
                pictures.drop_pending(&mut content.content, &committed.content);
            },
            cx,
        );
        self.pictures.forget_pending();
        cx.notify();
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
        let on_screen = self.on_screen.borrow().clone();
        let pictured: Vec<ManagedAssetId> = content
            .slides
            .iter()
            .filter(|slide| on_screen.contains(&slide.id))
            .filter_map(|slide| match slide.content {
                SlideContent::Image { image, .. } => image,
                SlideContent::Text { .. } => None,
            })
            .collect();
        let pictures = self.pictures.clone();
        self.shown.request(
            &pictured,
            move |asset, mut cx| async move { pictures.look(asset, &mut cx).await },
            Self::shown_mut,
            cx,
        );
        let keys = presentation_keys(&content.slides, |asset| self.shown.size(asset));
        let wanted: HashSet<SlideKey> = keys.iter().flatten().cloned().collect();
        self.slides.request(
            SlideKind::GeneralText,
            &wanted,
            |this: &mut Self| &mut this.slides,
            cx,
        );
        let held: HashSet<PresentationSlideId> =
            content.slides.iter().map(|slide| slide.id).collect();
        self.on_screen.borrow_mut().retain(|id| held.contains(id));
        self.texts.retain(|slot| match slot {
            Slot::SlideTime(id)
            | Slot::Header(id)
            | Slot::Body(id)
            | Slot::Footer(id)
            | Slot::Caption(id)
            | Slot::Description(id) => held.contains(&id),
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
            let (text, image) = (cx.weak_entity(), cx.weak_entity());
            let add = div()
                .flex()
                .flex_wrap()
                .gap(px(environment
                    .preferences()
                    .scale
                    .apply(tokens::spacing::RELATED)))
                .child(
                    Button::new("reusable-add-slide", "Add text Slide", environment)
                        .on_surface(palette.background)
                        .on_activate(move |_, cx| {
                            let _ = text.update(cx, |this, cx| {
                                this.add_slide(super::text_slide(), Slot::Body, cx);
                            });
                        }),
                )
                .child(
                    Button::new("reusable-add-image", "Add image Slide", environment)
                        .on_surface(palette.background)
                        .on_activate(move |_, cx| {
                            let _ = image.update(cx, |this, cx| {
                                this.add_slide(super::image_slide(), Slot::Header, cx);
                            });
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
