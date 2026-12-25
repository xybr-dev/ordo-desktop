//! How the Parish page is drawn.

use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnyElement, App, Context, Div, FocusHandle, FontWeight, IntoElement, KeyDownEvent,
    ParentElement, Role, ScrollHandle, SharedString, Styled, Window, canvas, div, prelude::*, px,
    rgb,
};
use ui::{
    environment::UiEnvironment,
    primitives::{Availability, button::Button, field::Field, focus_visible, list::Badge},
    tokens,
};

use super::{CHANGED_ELSEWHERE, Load, ParishPage};
use crate::{edit_session::SaveState, themes::library::view::reveal};

const ONCE: &str =
    "A new Mass copies these once. Changing them doesn't change Masses already made.";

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
            let location = self.draft.location().unwrap_or_default().to_owned();
            self.location.set_value(location, window, cx);
        }
        if let Some(name) = self.restore_add.take() {
            self.add.set_value(name, window, cx);
        }
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let gap = px(scale.apply(tokens::spacing::RELATED));
        let title = div()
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
            .children(self.save_label(environment, cx));
        let page = div()
            .debug_selector(|| "parish-page".into())
            .flex()
            .flex_col()
            .gap(px(scale.apply(tokens::spacing::GROUP)))
            .w_full()
            .text_color(rgb(palette.text))
            .child(title)
            .children(
                self.conflicted
                    .then(|| words("parish-conflict", CHANGED_ELSEWHERE.into())),
            )
            .child(
                div()
                    .debug_selector(|| "parish-name".into())
                    .flex()
                    .flex_col()
                    .child(muted("Parish name", environment))
                    .child(SharedString::from(
                        self.name
                            .clone()
                            .unwrap_or_else(|| "Not set up yet".to_owned()),
                    )),
            );
        match self.load {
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
        }
        .into_any_element()
    }

    fn save_label(&self, environment: UiEnvironment, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.save_state();
        if self.load != Load::Ready || (state == SaveState::Saved && self.conflicted) {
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
                        .debug_selector(|| "parish-save-state".into())
                        .child(state.label()),
                )
                .children((state == SaveState::CouldntSave).then(|| {
                    self.button(
                        "parish-retry",
                        "Retry save",
                        environment,
                        cx,
                        |page, _, cx| page.retry_save(cx),
                    )
                })),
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
        let names = self.draft.presiders().to_vec();
        let rows: Vec<AnyElement> = names
            .iter()
            .enumerate()
            .map(|(at, name)| self.presider(at, names.len(), name, environment, scroll, cx))
            .collect();
        let add_focus = self.add.focus_handle(cx);
        let add = div()
            .relative()
            .flex()
            .flex_wrap()
            .items_end()
            .gap(gap)
            .on_key_down(cx.listener(|page, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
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
            .child(keep_in_view(
                add_focus,
                self.revealed.clone(),
                scroll.clone(),
            ));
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
            .child(add)
            .children(
                self.add_refused
                    .clone()
                    .map(|why| words("parish-add-refused", why)),
            )
    }

    fn presider(
        &mut self,
        at: usize,
        count: usize,
        name: &str,
        environment: UiEnvironment,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let focus = self.row_focus(name, cx);
        let is_default = self.draft.default_presider() == Some(name);
        let row = div()
            .relative()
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
            .track_focus(&focus)
            .min_w_0()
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
            if blocked {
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
                .child(control(
                    "parish-rename",
                    "Rename",
                    |page, name, window, cx| {
                        page.begin_rename(name, window, cx);
                    },
                ))
                .child(control(
                    "parish-default",
                    if is_default {
                        "Clear default"
                    } else {
                        "Make default"
                    },
                    |page, name, _, cx| page.toggle_default(name, cx),
                ))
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
                .child(control(
                    "parish-remove",
                    "Remove",
                    |page, name, window, cx| {
                        page.remove_presider(name, window, cx);
                    },
                )),
        )
        .child(keep_in_view(focus, self.revealed.clone(), scroll.clone()))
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
            .child(keep_in_view(focus, self.revealed.clone(), scroll.clone()))
    }
}

/// A sentence on the page, such as why a name was refused.
fn words(selector: &'static str, text: SharedString) -> Div {
    div().debug_selector(move || selector.into()).child(text)
}

fn muted(text: &'static str, environment: UiEnvironment) -> Div {
    div()
        .text_color(rgb(tokens::palette(environment.appearance()).text_muted))
        .child(text)
}

/// Scrolls the page to what holds `focus` when the keyboard lands on it below
/// the fold, once, so the operator can still scroll away.
fn keep_in_view(
    focus: FocusHandle,
    revealed: Rc<RefCell<Option<FocusHandle>>>,
    scroll: ScrollHandle,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            if focus.is_focused(window) && revealed.borrow().as_ref() != Some(&focus) {
                *revealed.borrow_mut() = Some(focus.clone());
                reveal(scroll.clone(), bounds, window);
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}
