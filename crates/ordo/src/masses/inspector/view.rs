//! The pane: the walk in its header, the whole 16:9 frame, the operator's own
//! words below it and what else there is to know.

use gpui::{
    AnyElement, App, Context, Div, IntoElement, ParentElement, Role, SharedString, Styled, canvas,
    div, prelude::*, px, rgb,
};
use ui::{
    assets::icon,
    primitives::{Availability, button::Button},
    tokens,
};

use super::{
    Drawn, Inspector, Scope,
    cues::{Entry, List, PROMPT, Screen, Shown},
};
use crate::{canonical_views::live_viewport, three_panes::Look};

/// The frame's width before the pane is laid out, before the Interface scale:
/// the narrowest pane less its margins.
const FIRST_WIDTH: f32 = 268.0;
/// Said when the records can't be read.
const UNREAD: &str = "The parish records can\u{2019}t be read.";
/// Said while the Cues are listed.
pub(super) const LOADING: &str = "Loading\u{2026}";
/// Said in the frame's place when the Cue changes nothing on the screen.
const AS_IT_IS: &str = "The screen stays as it is.";

impl Inspector {
    /// The header, which holds the walk, and what the current Cue shows.
    pub(in crate::masses) fn element(&mut self, look: Look, cx: &mut Context<Self>) -> (Div, Div) {
        let list = self.list.clone();
        let list = list.as_deref();
        let entry = list.and_then(|list| list.entries.get(self.at));
        let unread = self.unread(cx);
        let header = self.header(entry, look, cx);
        let body = look.stack().w_full().gap(look.size(tokens::spacing::GROUP));
        let Some(list) = list else {
            return (header, body.child(look.meta(self.without_cues(cx))));
        };
        let Some(entry) = entry else {
            let none = self.without_cues(cx);
            let said = div().debug_selector(move || format!("inspector-none-{none}"));
            return (header, body.child(said.child(look.meta(none))));
        };
        let body = body
            .child(self.frame(list, entry, unread, look, cx))
            .children(private_words(entry, look))
            .child(self.facts(list, entry, unread, look));
        (header, body)
    }

    /// Why there is no Cue to see.
    pub(super) fn without_cues(&self, cx: &App) -> &'static str {
        match self.list.as_deref() {
            Some(list) => list.none,
            None if self.unread(cx) && self.kept.snapshot.is_none() => UNREAD,
            None => LOADING,
        }
    }

    /// The walk and the frame, with one line that says what the Slide is and
    /// whether it fits, for the Mass Theme chooser.
    pub(in crate::masses) fn preview(&mut self, look: Look, cx: &mut Context<Self>) -> Div {
        let list = self.list.clone();
        let entry = list.as_deref().and_then(|list| list.entries.get(self.at));
        let unread = self.unread(cx);
        let header = self.header(entry, look, cx);
        let (frame, said) = match list.as_deref().zip(entry) {
            Some((list, entry)) => (
                self.frame(list, entry, unread, look, cx),
                self.verdict(list, entry),
            ),
            None => {
                let said = if unread { UNREAD } else { LOADING };
                let width = self
                    .width
                    .unwrap_or_else(|| f32::from(look.size(FIRST_WIDTH)));
                // The line under it keeps its room.
                (div().child(words(said, width, look)), "\u{a0}".to_owned())
            }
        };
        let selector = format!("inspector-verdict-{said}");
        look.stack()
            .w_full()
            .child(header)
            .child(frame)
            .child(look.meta(said).debug_selector(move || selector))
    }

    /// What the Slide on show is and what is wrong with it.
    fn verdict(&self, list: &List, entry: &Entry) -> String {
        let mut said = vec![entry.kind.to_owned()];
        if let Some(Screen::Slide(place, _)) = list.screen(self.at) {
            let drawn = self.drawn.as_ref();
            match drawn.filter(|drawn| self.fresh && drawn.place == place) {
                None => said.push(fitting(None).to_owned()),
                // The frame's place says why.
                Some(drawn) if drawn.frame.is_err() => {}
                Some(drawn) => {
                    said.push(fitting(Some(drawn)).to_owned());
                    said.extend(wrong_with(drawn));
                }
            }
        }
        said.join(" \u{b7} ")
    }

    fn header(&self, entry: Option<&Entry>, look: Look, cx: &mut Context<Self>) -> Div {
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(look.size(tokens::spacing::RELATED))
            .when(!look.slid, |row| row.child(look.strong("Inspector")));
        let header = look.stack();
        let Some((entry, list)) = entry.zip(self.list.as_deref()) else {
            return header.child(row);
        };
        let count = list.entries.len();
        // A prompt, a Wait, a Hold and a Blackout are the operator's.
        let operator = entry.is_operators().then(|| {
            look.meta("Operator only")
                .debug_selector(|| "inspector-operator-only".into())
        });
        let button = |id: &'static str,
                      label: &'static str,
                      glyph: &'static str,
                      forward: bool,
                      end: bool| {
            let inspector = cx.weak_entity();
            Button::new(id, label, look.environment)
                .icon(glyph)
                .icon_only()
                .quiet()
                .on_surface(look.surface())
                .track_focus(&self.buttons[usize::from(forward)])
                .availability(match end {
                    true => Availability::Disabled,
                    false => Availability::Available,
                })
                .on_activate(move |window, cx| {
                    let _ = inspector.update(cx, |inspector, cx| {
                        inspector.step(forward, window, cx);
                    });
                })
        };
        let previous = button(
            "inspector-previous",
            "Previous Cue",
            icon::CHEVRON_LEFT,
            false,
            self.at == 0,
        );
        let next = button(
            "inspector-next",
            "Next Cue",
            icon::CHEVRON_RIGHT,
            true,
            self.at + 1 >= count,
        );
        let position = self.position(list, self.at);
        let selector = format!("inspector-position-{position}");
        let position = look.meta(position).debug_selector(move || selector);
        let row = match self.scope() {
            // The name of an item is cut rather than moving the buttons.
            Some(Scope::Mass { .. }) => row
                .flex_nowrap()
                .child(position.flex_1().min_w_0().truncate())
                .child(previous)
                .child(next),
            _ => row
                .child(div().flex_1())
                .child(previous)
                .child(position)
                .child(next),
        };
        // On its own line under the buttons, so that it moves neither of them.
        header.child(row).children(operator)
    }

    /// The frame's place at the pane's width: the Slide, black, or why there
    /// is nothing to show.
    fn frame(
        &self,
        list: &List,
        entry: &Entry,
        unread: bool,
        look: Look,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = self
            .width
            .unwrap_or_else(|| f32::from(look.size(FIRST_WIDTH)));
        let shown = match list.screen(self.at) {
            Some(Screen::Slide(place, _)) => {
                let drawn = self.drawn.as_ref().filter(|drawn| drawn.place == place);
                match drawn {
                    Some(Drawn {
                        frame: Ok(frame),
                        image,
                        ..
                    }) => {
                        let lines = frame
                            .header_lines()
                            .iter()
                            .chain(frame.body_lines())
                            .chain(frame.footer_lines());
                        let text: Vec<&str> = lines.map(|line| line.text.as_str()).collect();
                        let first = text.first().copied().unwrap_or_default();
                        let name = format!("Congregation frame: {}, {first}", entry.kind);
                        let picture = live_viewport(
                            Some(frame.clone()),
                            image.clone(),
                            width,
                            None,
                            look.environment,
                        );
                        let said = Some(text.join(" "));
                        pictured("inspector-frame-slide", name, said, picture)
                    }
                    // A Wait says only that it changes nothing.
                    Some(Drawn { frame: Err(_), .. }) if matches!(entry.shown, Shown::Wait) => {
                        words(AS_IT_IS, width, look)
                    }
                    Some(Drawn {
                        frame: Err(why), ..
                    }) => words(why, width, look),
                    None => words("Drawing\u{2026}", width, look),
                }
            }
            Some(Screen::Black) => {
                let picture = live_viewport(None, None, width, None, look.environment);
                let name = "Congregation frame: black".to_owned();
                pictured("inspector-frame-black", name, None, picture)
            }
            Some(Screen::AsItIs) => words(AS_IT_IS, width, look),
            Some(Screen::Cannot(why)) => words(why, width, look),
            Some(Screen::Loading) if unread => words(UNREAD, width, look),
            Some(Screen::Loading) => words("Loading\u{2026}", width, look),
            None => div().into_any_element(),
        };
        let inspector = cx.weak_entity();
        let measure = canvas(
            move |bounds, window, cx| {
                let now = f32::from(bounds.size.width);
                if (now - width).abs() >= 0.5 {
                    window.defer(cx, move |_, cx| {
                        let _ = inspector.update(cx, |inspector, cx| {
                            inspector.width = Some(now);
                            cx.notify();
                        });
                    });
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .relative()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .child(shown)
            .child(measure)
    }

    /// The kind of the Cue, what the congregation sees, the Theme, whether the
    /// Slide fits and what else is wrong with it.
    fn facts(
        &self,
        list: &List,
        entry: &Entry,
        unread: bool,
        look: Look,
    ) -> impl IntoElement + use<> {
        let drawn = match list.screen(self.at) {
            Some(Screen::Slide(place, _)) => {
                self.drawn.as_ref().filter(|drawn| drawn.place == place)
            }
            _ => None,
        };
        let cannot = drawn.is_some_and(|drawn| drawn.frame.is_err());
        let sees = match entry.shown {
            Shown::Wait => "Unchanged",
            Shown::Black => "Black",
            Shown::Unavailable(_) => "Can\u{2019}t be shown",
            Shown::Loading if unread => "Not known",
            Shown::Loading => "Loading",
            Shown::Slide(_) if cannot => "Can\u{2019}t be shown",
            Shown::Slide(_) => "This slide",
        };
        let mut facts = vec![
            ("Cue", entry.kind.to_owned()),
            ("Congregation sees", sees.to_owned()),
        ];
        // What is drawn may be from before the last change.
        let drawn = drawn.filter(|_| self.fresh);
        if let Some(theme) = &list.theme {
            let mut said = theme.name.clone();
            if theme.own {
                said.push_str(" \u{b7} item override");
            }
            if theme.unusable {
                said.push_str(" (the chosen Theme can\u{2019}t be used)");
            }
            facts.push(("Theme", said));
        }
        if matches!(entry.shown, Shown::Slide(_)) && !cannot {
            facts.push(("Slide", fitting(drawn).to_owned()));
        }
        // A Wait does not say again what is wrong with the Slide it leaves up.
        if let Some(drawn) = drawn.filter(|_| !matches!(entry.shown, Shown::Wait)) {
            facts.extend(wrong_with(drawn).map(|problem| ("Warning", problem)));
        }
        let rows = facts.into_iter().enumerate().map(|(at, (label, value))| {
            let selector = format!("inspector-{label}-{value}");
            div()
                .id(("inspector-fact", at))
                .debug_selector(move || selector)
                .role(Role::ListItem)
                .aria_label(format!("{label}: {value}"))
                .flex()
                .flex_col()
                .child(look.meta(label))
                .child(value)
        });
        look.stack()
            .id("inspector-facts")
            .role(Role::List)
            .aria_label("About this Cue")
            .children(rows)
    }
}

/// Whether the Slide fits; `None` is one still being drawn.
fn fitting(drawn: Option<&Drawn>) -> &'static str {
    match drawn {
        Some(drawn) if drawn.frame.is_ok() && drawn.too_long.is_none() => "Fits",
        Some(_) => "Doesn\u{2019}t fit the screen",
        None => "Checking\u{2026}",
    }
}

/// What else is wrong with the Slide.
fn wrong_with(drawn: &Drawn) -> impl Iterator<Item = String> + '_ {
    let problems = drawn.problems.iter().map(|problem| (*problem).to_owned());
    drawn.missing.clone().into_iter().chain(problems)
}

/// The operator's own words for a Cue, outside its frame.
fn private_words(entry: &Entry, look: Look) -> Option<impl IntoElement + use<>> {
    let text = match &entry.private {
        Some(private) => private.for_operator().to_owned(),
        None if entry.kind == PROMPT => "(no prompt yet)".to_owned(),
        None => return None,
    };
    let heading = format!("For you only \u{b7} {}", entry.lead);
    let selector = format!("inspector-private-{}-{text}", entry.lead);
    let words = look
        .stack()
        .id("inspector-private")
        .debug_selector(move || selector)
        .role(Role::Note)
        .aria_label(SharedString::from(heading.clone()))
        .aria_description(SharedString::from(text.clone()))
        .border_l_2()
        .border_color(rgb(look.palette.border))
        .pl(look.size(tokens::spacing::RELATED))
        .child(look.meta(heading))
        .child(text);
    Some(words)
}

/// A frame the congregation could be shown: named for assistive technology,
/// with the whole of its text as the description.
fn pictured(
    selector: &'static str,
    name: String,
    said: Option<String>,
    picture: AnyElement,
) -> AnyElement {
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .role(Role::Image)
        .aria_label(SharedString::from(name))
        .when_some(said, |frame, said| {
            frame.aria_description(SharedString::from(said))
        })
        .child(picture)
        .into_any_element()
}

/// Words in the frame's place. It is not black, so that it is never taken for
/// what the congregation sees.
fn words(said: &str, width: f32, look: Look) -> AnyElement {
    let selector = format!("inspector-frame-words-{said}");
    div()
        .debug_selector(move || selector)
        .w(px(width))
        .h(px(width * 9.0 / 16.0))
        .flex()
        .items_center()
        .justify_center()
        .text_center()
        .p(look.size(tokens::spacing::RELATED))
        .rounded(px(tokens::radius::SLIDE_VIEWPORT))
        .bg(rgb(look.palette.surface_secondary))
        .child(said.to_owned())
        .into_any_element()
}
