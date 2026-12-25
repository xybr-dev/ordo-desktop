//! The pane: the walk in its header, the whole 16:9 frame, the operator's own
//! words below it and what else there is to know.

use gpui::{
    AnyElement, Context, Div, IntoElement, ParentElement, Role, SharedString, Styled, canvas, div,
    prelude::*, px, rgb,
};
use ui::{
    assets::icon,
    primitives::{Availability, button::Button},
    tokens,
};

use super::{
    Drawn, Inspector,
    cues::{Entry, List, PROMPT, Screen, Shown},
};
use crate::{canonical_views::live_viewport, three_panes::Look};

/// The frame's width before the pane is laid out, before the Interface scale:
/// the narrowest pane less its margins.
const FIRST_WIDTH: f32 = 268.0;

impl Inspector {
    /// The header, which holds the walk, and what the current Cue shows.
    pub(in crate::masses) fn element(&mut self, look: Look, cx: &mut Context<Self>) -> (Div, Div) {
        let list = self.list.clone();
        let list = list.as_deref();
        let entry = list.and_then(|list| list.entries.get(self.at));
        let header = self.header(entry, look, cx);
        let body = look.stack().w_full().gap(look.size(tokens::spacing::GROUP));
        let Some(list) = list else {
            let gave_up = self.asked.as_ref().is_some_and(|asked| {
                self.kept.snapshot.is_none() && self.readiness.read(cx).gave_up(asked.plan)
            });
            let said = match gave_up {
                true => "The parish records can\u{2019}t be read.",
                false => "Loading\u{2026}",
            };
            return (header, body.child(look.meta(said)));
        };
        let Some(entry) = entry else {
            let none = list.none;
            let said = div().debug_selector(move || format!("inspector-none-{none}"));
            return (header, body.child(said.child(look.meta(none))));
        };
        let body = body
            .child(self.frame(list, look, cx))
            .children(private_words(entry, look))
            .child(self.facts(list, entry, look));
        (header, body)
    }

    fn header(&self, entry: Option<&Entry>, look: Look, cx: &mut Context<Self>) -> Div {
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(look.size(tokens::spacing::RELATED))
            .when(!look.slid, |header| header.child(look.strong("Inspector")));
        let Some((entry, count)) = entry.zip(self.list.as_ref().map(|list| list.entries.len()))
        else {
            return header;
        };
        // A prompt, a Wait, a Hold and a Blackout are the operator's.
        let operator = matches!(entry.shown, Shown::Black | Shown::Wait).then(|| {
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
        let position = format!("Cue {} of {count}", self.at + 1);
        let selector = format!("inspector-position-{position}");
        header
            .children(operator)
            .child(div().flex_1())
            .child(previous)
            .child(look.meta(position).debug_selector(move || selector))
            .child(next)
    }

    /// The frame's place at the pane's width: the Slide, black, or why there
    /// is nothing to show.
    fn frame(&self, list: &List, look: Look, cx: &mut Context<Self>) -> Div {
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
                        let name = format!("Congregation frame: {}", text.join(" "));
                        let picture = live_viewport(
                            Some(frame.clone()),
                            image.clone(),
                            width,
                            None,
                            look.environment,
                        );
                        pictured("inspector-frame-slide", name, picture)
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
                pictured("inspector-frame-black", name, picture)
            }
            Some(Screen::AsItIs) => words("The screen stays as it is.", width, look),
            Some(Screen::Cannot(why)) => words(why, width, look),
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

    /// What the congregation sees, the Theme, whether the Slide fits and what
    /// else is wrong with it.
    fn facts(&self, list: &List, entry: &Entry, look: Look) -> impl IntoElement + use<> {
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
            Shown::Loading => "Loading",
            Shown::Slide(_) if cannot => "Can\u{2019}t be shown",
            Shown::Slide(_) => "This slide",
        };
        let mut facts = vec![("Congregation sees", sees.to_owned())];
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
            let fits = match drawn {
                Some(drawn) if drawn.fits => "Fits",
                Some(_) => "Doesn\u{2019}t fit the screen",
                None => "Checking\u{2026}",
            };
            facts.push(("Slide", fits.to_owned()));
        }
        if let Some(drawn) = drawn {
            let problems = drawn.problems.iter().map(|problem| (*problem).to_owned());
            let wrong = drawn.missing.clone().into_iter().chain(problems);
            facts.extend(wrong.map(|problem| ("Warning", problem)));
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
        .aria_label(SharedString::from(format!("{heading}: {text}")))
        .border_l_2()
        .border_color(rgb(look.palette.border))
        .pl(look.size(tokens::spacing::RELATED))
        .child(look.meta(heading))
        .child(text);
    Some(words)
}

/// A frame the congregation could be shown, named for assistive technology.
fn pictured(selector: &'static str, name: String, picture: AnyElement) -> AnyElement {
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .role(Role::Image)
        .aria_label(SharedString::from(name))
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
