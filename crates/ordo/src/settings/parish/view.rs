//! How the Parish page is drawn.

use gpui::{
    AnyElement, App, Context, Div, FocusHandle, FontWeight, IntoElement, KeyDownEvent,
    ParentElement, Role, ScrollHandle, SharedString, Styled, Window, div, prelude::*, px, rgb,
};
use ui::{
    environment::UiEnvironment,
    primitives::{Availability, button::Button, field::Field, focus_visible, list::Badge},
    tokens,
};

use super::{Load, ManageChoirs, ParishPage};
use crate::{edit_session::SaveState, follow::follow, themes::library::view::reveal};

const ONCE: &str =
    "A new Mass copies these once. Changing them doesn't change Masses already made.";
const CHANGED_ELSEWHERE: &str = "The Parish settings were changed elsewhere. Nothing was overwritten, and your changes are still shown here.";
const HELD: &str = "The list can't be changed until the save is retried.";
/// The least a name is given before its buttons wrap under it, so that large
/// text does not squeeze it.
const NAME_MIN_WIDTH: f32 = 160.0;
/// Which part of the page each follower watches, after the rows of the list.
const TITLE_AT: usize = usize::MAX;
const ADD_AT: usize = usize::MAX - 1;
const LOCATION_AT: usize = usize::MAX - 2;
const CHOIRS_AT: usize = usize::MAX - 3;

impl ParishPage {
    /// The page, inside the shell's scrolling viewer, which `scroll` belongs to.
    pub(crate) fn render(
        &mut self,
        environment: UiEnvironment,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if std::mem::take(&mut self.location_stale) {
            let draft = self.draft(cx);
            let location = draft.location().unwrap_or_default().to_owned();
            self.location.set_value(location, window, cx);
        }
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let gap = px(scale.apply(tokens::spacing::RELATED));
        let title = div()
            .relative()
            .track_focus(&self.title_part)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(gap)
            .child(
                div()
                    .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Parish"),
            )
            .child(div().flex_1())
            .children(self.save_label(environment, cx))
            .children(self.conflicted().then(|| {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(gap)
                    .child(words("parish-conflict", CHANGED_ELSEWHERE.into()))
                    .child(self.button(
                        "parish-reload",
                        "Discard my changes and reload",
                        environment,
                        cx,
                        |page, window, cx| page.discard(window, cx),
                    ))
            }))
            .child(self.follow_part(TITLE_AT, self.title_part.clone(), &scroll));
        let page = div()
            .debug_selector(|| "parish-page".into())
            .flex()
            .flex_col()
            .gap(px(scale.apply(tokens::spacing::GROUP)))
            .w_full()
            .text_color(rgb(palette.text))
            .child(title)
            .child(
                div()
                    .debug_selector(|| "parish-name".into())
                    .flex()
                    .flex_col()
                    .child(muted("Parish name", environment))
                    .child(SharedString::from(match &self.name {
                        Some(name) => name.clone(),
                        None if self.name_unread => "Can't be read".to_owned(),
                        None => "Not set up yet".to_owned(),
                    })),
            );
        let page = match self.load() {
            Load::Loading => page.child(words(
                "parish-loading",
                "Reading the Parish defaults\u{2026}".into(),
            )),
            Load::Unreadable => page
                .child(words(
                    "parish-unreadable",
                    "The Parish defaults can't be read.".into(),
                ))
                .child(div().flex().child(self.button(
                    "parish-read-again",
                    "Try again",
                    environment,
                    cx,
                    |page, _, cx| page.refresh(cx),
                ))),
            Load::Damaged => page
                .child(words(
                    "parish-damaged",
                    "The Parish defaults can't be read. Start again replaces them with none."
                        .into(),
                ))
                .children(self.start_failed.then(|| {
                    words(
                        "parish-start-failed",
                        "Couldn't start again. Try again.".into(),
                    )
                }))
                .child(div().flex().child(self.button(
                    "parish-start-again",
                    "Start again",
                    environment,
                    cx,
                    |page, window, cx| page.ask_to_start_again(window, cx),
                ))),
            Load::Ready => page
                .child(muted(ONCE, environment))
                .child(self.presiders(environment, &scroll, cx))
                .child(self.location_row(environment, &scroll, cx)),
        };
        page.child(self.choirs_row(environment, &scroll, cx))
            .into_any_element()
    }

    fn save_label(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.save_state(cx);
        if self.load() != Load::Ready {
            return None;
        }
        let scale = environment.preferences().scale;
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .child(
                    div()
                        .id("parish-save-state")
                        .debug_selector(|| "parish-save-state".into())
                        .role(Role::Status)
                        .child(state.label()),
                )
                .children(
                    (state == SaveState::CouldntSave && self.can_retry()).then(|| {
                        self.button(
                            "parish-retry",
                            "Retry save",
                            environment,
                            cx,
                            |page, _, cx| page.retry_save(cx),
                        )
                    }),
                ),
        )
    }

    fn button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: &'static str,
        environment: UiEnvironment,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        let weak = cx.weak_entity();
        Button::new(id, label, environment)
            .on_surface(tokens::palette(environment.appearance()).background)
            .on_activate(move |window: &mut Window, cx: &mut App| {
                let _ = weak.update(cx, |page, cx| run(page, window, cx));
            })
    }

    fn presiders(
        &mut self,
        environment: UiEnvironment,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let gap = px(scale.apply(tokens::spacing::RELATED));
        let draft = self.draft(cx);
        let names = draft.presiders();
        let rows: Vec<AnyElement> = names
            .iter()
            .enumerate()
            .map(|(at, name)| {
                let is_default = draft.default_presider() == Some(name.as_str());
                let place = (at, names.len(), is_default);
                self.presider(place, name, environment, scroll, cx)
            })
            .collect();
        let held = self.held(cx).is_some() && !self.conflicted();
        let add = div()
            .relative()
            .track_focus(&self.add_part)
            .flex()
            .flex_wrap()
            .items_end()
            .gap(gap)
            .on_key_down(cx.listener(|page, event: &KeyDownEvent, window, cx| {
                // Enter on the Add button is the button's own.
                if event.keystroke.key == "enter"
                    && !event.keystroke.modifiers.modified()
                    && page.add.focus_handle(cx).is_focused(window)
                {
                    page.add_presider(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(Field::new(
                "parish-add-input",
                "New Regular Presider",
                &self.add,
                environment,
            ))
            .child(
                self.button("parish-add", "Add", environment, cx, |page, window, cx| {
                    page.add_presider(window, cx)
                }),
            )
            .child(self.follow_part(ADD_AT, self.add_part.clone(), scroll));
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Regular Presiders"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .border_color(rgb(palette.border))
                    .children(rows),
            )
            .children(held.then(|| words("parish-held", HELD.into())))
            .child(add)
            .children(
                self.add_refused
                    .clone()
                    .map(|why| words("parish-add-refused", why)),
            )
    }

    /// One listed name, where `(at, count, is_default)` is its place.
    fn presider(
        &mut self,
        (at, count, is_default): (usize, usize, bool),
        name: &str,
        environment: UiEnvironment,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let focus = self.row_focus(name, cx);
        let held = self.held(cx).is_some();
        let row = div()
            .relative()
            .track_focus(&focus.row)
            .flex()
            .flex_col()
            .py(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
            .border_b(px(tokens::border::SEPARATOR))
            .border_color(rgb(palette.border));
        if self.renaming.as_deref() == Some(name) {
            let old = name.to_owned();
            return row
                .on_key_down(cx.listener(move |page, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    match event.keystroke.key.as_str() {
                        "enter" => {
                            page.commit_rename(cx);
                            if page.renaming.is_none() {
                                let typed = page.rename.value(cx);
                                page.focus_row(typed.trim(), window, cx);
                            }
                        }
                        "escape" => {
                            page.cancel_rename(cx);
                            page.focus_row(&old, window, cx);
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                }))
                .child(
                    Field::new(
                        "parish-rename-input",
                        "Presider name",
                        &self.rename,
                        environment,
                    )
                    .label_hidden(),
                )
                .children(
                    self.rename_refused
                        .clone()
                        .map(|why| words("parish-rename-refused", why)),
                )
                .into_any_element();
        }
        let label = div()
            .id(("parish-presider", at))
            .debug_selector(move || format!("parish-presider-{at}"))
            .role(Role::Group)
            .aria_label(SharedString::from(name.to_owned()))
            .track_focus(&focus.name)
            .min_w(px(scale.apply(NAME_MIN_WIDTH)))
            .flex_1()
            .child(SharedString::from(name.to_owned()));
        let control =
            |id: &'static str,
             text: &'static str,
             run: fn(&mut Self, &str, &mut Window, &mut Context<Self>)| {
                let owned = name.to_owned();
                self.button((id, at), text, environment, cx, move |page, window, cx| {
                    run(page, &owned, window, cx)
                })
                .name(format!("{text} {name}"))
            };
        let end = |blocked: bool| {
            if blocked || held {
                Availability::Disabled
            } else {
                Availability::Available
            }
        };
        let moved = name.to_owned();
        row.on_key_down(cx.listener(move |page, event: &KeyDownEvent, window, cx| {
            let keys = event.keystroke.modifiers;
            let down = event.keystroke.key == "down";
            if keys.alt && !keys.control && !keys.shift && (down || event.keystroke.key == "up") {
                page.move_presider(&moved, down, window, cx);
                cx.stop_propagation();
            }
        }))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .child(focus_visible(label, environment, palette.background))
                .children(is_default.then(|| Badge::new("Default", environment)))
                .child(
                    control("parish-rename", "Rename", |page, name, window, cx| {
                        page.begin_rename(name, window, cx);
                    })
                    .availability(end(false)),
                )
                .child(
                    control(
                        "parish-default",
                        if is_default {
                            "Clear default"
                        } else {
                            "Make default"
                        },
                        |page, name, _, cx| page.toggle_default(name, cx),
                    )
                    .availability(end(false)),
                )
                .child(
                    control("parish-up", "Move up", |page, name, window, cx| {
                        page.move_presider(name, false, window, cx);
                    })
                    .availability(end(at == 0)),
                )
                .child(
                    control("parish-down", "Move down", |page, name, window, cx| {
                        page.move_presider(name, true, window, cx);
                    })
                    .availability(end(at + 1 == count)),
                )
                .child(
                    control("parish-remove", "Remove", |page, name, window, cx| {
                        page.remove_presider(name, window, cx);
                    })
                    .availability(end(false)),
                ),
        )
        .child(self.follow_part(at, focus.row, scroll))
        .into_any_element()
    }

    fn location_row(&self, environment: UiEnvironment, scroll: &ScrollHandle, cx: &App) -> Div {
        let field = Field::new(
            "parish-location-input",
            "Default Mass location",
            &self.location,
            environment,
        )
        .placeholder("None");
        let focus = self.location.focus_handle(cx);
        div()
            .relative()
            .flex()
            .flex_col()
            .child(field)
            .child(self.follow_part(LOCATION_AT, focus, scroll))
    }

    /// The way to the Choirs, which are not kept here.
    fn choirs_row(
        &self,
        environment: UiEnvironment,
        scroll: &ScrollHandle,
        cx: &Context<Self>,
    ) -> Div {
        let scale = environment.preferences().scale;
        div()
            .relative()
            .track_focus(&self.choirs_part)
            .flex()
            .flex_col()
            .items_start()
            .gap(px(scale.apply(tokens::spacing::RELATED)))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Choirs"))
            .child(muted("Choirs are kept in the Library.", environment))
            .child(self.button(
                "parish-choirs",
                "Manage Choirs",
                environment,
                cx,
                |_, _, cx| cx.emit(ManageChoirs),
            ))
            .child(self.follow_part(CHOIRS_AT, self.choirs_part.clone(), scroll))
    }

    /// Scrolls the page to a part when the keyboard comes into it.
    fn follow_part(&self, at: usize, part: FocusHandle, scroll: &ScrollHandle) -> impl IntoElement {
        let scroll = scroll.clone();
        follow(
            (at, part),
            self.revealed.clone(),
            move |bounds, window, _| {
                reveal(scroll, bounds, window);
            },
        )
    }
}

/// A sentence on the page, such as why a name was refused.
fn words(selector: &'static str, text: SharedString) -> impl IntoElement {
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .role(Role::Status)
        .child(text)
}

fn muted(text: &'static str, environment: UiEnvironment) -> Div {
    div()
        .text_color(rgb(tokens::palette(environment.appearance()).text_muted))
        .child(text)
}
