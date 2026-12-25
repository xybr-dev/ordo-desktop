//! Where the three panes go at each width, the slideovers that hold the ones
//! that do not fit (`DESIGN.md`), and the parts both panes are built of.

use std::collections::BTreeSet;

use gpui::{
    AnyElement, Context, Div, FocusHandle, FontWeight, IntoElement, ParentElement, Pixels,
    SharedString, Styled, WeakEntity, Window, canvas, div, prelude::*, px, rgb,
};
use ui::{
    environment::{InterfaceScale, UiEnvironment},
    overlay::{Overlay, escape_first},
    primitives::field::Field,
    tokens,
};

use super::{TemplateEditor, fields::Text};
use crate::{
    commands::registry::{EDIT_SESSION_CONTEXT, Redo, Undo},
    themes::library::view::reveal,
};

/// The outline's widest and, from `DESIGN.md`, its narrowest.
const OUTLINE_WIDTH: f32 = 360.0;
const OUTLINE_MIN_WIDTH: f32 = 240.0;
/// The narrowest item pane that still reads as an editor (`DESIGN.md`).
const ITEM_MIN_WIDTH: f32 = 520.0;
/// The details pane, which is `DESIGN.md`'s Inspector.
const DETAILS_WIDTH: f32 = 300.0;
/// A slideover's margins, header and padding, which the outline's own height
/// has to stop short of so that only the outline scrolls.
const SLIDEOVER_CHROME: f32 = 160.0;

/// How many panes fit beside each other. The details pane gives way first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Layout {
    Three,
    Two,
    One,
}

impl Layout {
    fn of(width: f32, scale: InterfaceScale) -> Self {
        let two = OUTLINE_MIN_WIDTH + ITEM_MIN_WIDTH;
        if width >= scale.apply(two + DETAILS_WIDTH) {
            Self::Three
        } else if width >= scale.apply(two) {
            Self::Two
        } else {
            Self::One
        }
    }
}

/// A pane that may have to be a slideover.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Side {
    Outline,
    Details,
}

impl Side {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Outline => "Outline",
            Self::Details => "Template details",
        }
    }
}

/// What a pane is drawn with.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub environment: UiEnvironment,
    pub palette: tokens::Palette,
    /// Whether this is the details pane, not the item pane.
    details: bool,
    /// Whether the pane is in a slideover, which does its own scrolling.
    pub slid: bool,
}

impl Look {
    fn item(environment: UiEnvironment) -> Self {
        Self {
            environment,
            palette: tokens::palette(environment.appearance()),
            details: false,
            slid: false,
        }
    }

    fn details(environment: UiEnvironment, slid: bool) -> Self {
        Self {
            details: true,
            slid,
            ..Self::item(environment)
        }
    }

    /// What the pane is drawn on.
    pub(super) fn surface(self) -> u32 {
        match self.details {
            true => self.palette.surface,
            false => self.palette.background,
        }
    }

    pub(super) fn size(self, value: f32) -> Pixels {
        px(self.environment.preferences().scale.apply(value))
    }

    /// A column of parts that belong together.
    pub(super) fn stack(self) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(self.size(tokens::spacing::RELATED_TIGHT))
    }

    /// The column a whole pane is.
    pub(super) fn column(self) -> Div {
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(self.size(tokens::spacing::GROUP))
            .text_color(rgb(self.palette.text))
    }

    pub(super) fn label(self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(self.size(tokens::typography::LABEL.size))
            .text_color(rgb(self.palette.text_muted))
            .child(text.into())
    }

    pub(super) fn meta(self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(self.size(tokens::typography::META.size))
            .text_color(rgb(self.palette.text_muted))
            .child(text.into())
    }

    pub(super) fn strong(self, text: impl Into<SharedString>) -> Div {
        div().font_weight(FontWeight::SEMIBOLD).child(text.into())
    }
}

/// A text field of a pane.
pub(super) struct TextRow {
    pub which: Text,
    pub selector: &'static str,
    pub label: &'static str,
    pub placeholder: &'static str,
}

/// The set with `value` put in, or taken out.
pub(super) fn toggled<T: Copy + Ord>(named: &BTreeSet<T>, value: T) -> BTreeSet<T> {
    let mut named = named.clone();
    if !named.remove(&value) {
        named.insert(value);
    }
    named
}

/// Ctrl+Z and redo reach the editor from `element`, on the page or on a
/// slideover.
pub(super) fn edit_keys<E: InteractiveElement>(
    element: E,
    editor: WeakEntity<TemplateEditor>,
) -> E {
    let redo = editor.clone();
    element
        .key_context(EDIT_SESSION_CONTEXT)
        .on_action(move |_: &Undo, _, cx| {
            let _ = editor.update(cx, |editor, cx| editor.undo(cx));
        })
        .on_action(move |_: &Redo, _, cx| {
            let _ = redo.update(cx, |editor, cx| editor.redo(cx));
        })
}

impl TemplateEditor {
    pub(super) fn is_fixed(&self, side: Side) -> bool {
        match side {
            Side::Outline => self.layout != Layout::One,
            Side::Details => self.layout == Layout::Three,
        }
    }

    pub(super) fn opener(&self, side: Side) -> &FocusHandle {
        match side {
            Side::Outline => &self.openers[0],
            Side::Details => &self.openers[1],
        }
    }

    /// The panes that need a button to open them.
    pub(super) fn hidden(&self) -> impl Iterator<Item = Side> + '_ {
        [Side::Outline, Side::Details]
            .into_iter()
            .filter(|side| !self.is_fixed(*side))
    }

    pub(super) fn open_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlays.depth(cx) > 0 {
            return;
        }
        // Where the keyboard goes back to when it closes.
        self.opener(side).clone().focus(window, cx);
        let (body, closed) = (cx.weak_entity(), cx.weak_entity());
        self.openings[side as usize] += 1;
        let opening = self.openings[side as usize];
        let overlay = Overlay::slideover(side.title())
            .body(move |environment, window, cx| {
                body.update(cx, |editor, cx| {
                    editor.side_body((side, opening), environment, window, cx)
                })
                .unwrap_or_else(|_| div().into_any_element())
            })
            .on_close(move |_, cx| {
                // It may close from inside the editor's own update.
                let closed = closed.clone();
                cx.defer(move |cx| {
                    let _ = closed.update(cx, |editor, cx| {
                        let latest = editor.openings[side as usize] == opening;
                        if latest && editor.side.is_some_and(|(held, _)| held == side) {
                            editor.side = None;
                        }
                        cx.notify();
                    });
                });
            });
        let id = self.overlays.open(overlay, window, cx);
        self.side = Some((side, id));
        // On the pane, so Ctrl+Z works before a control has the keyboard.
        self.panes[side as usize].focus(window, cx);
    }

    /// Closes the slideover, if one is open.
    pub(crate) fn close_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, id)) = self.side.take() {
            self.overlays.close(id, window, cx);
        }
    }

    fn side_body(
        &mut self,
        (side, opening): (Side, usize),
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // A pane is drawn once: not on a surface still leaving after it was
        // opened again, and not on any once it has its place back.
        if self.is_fixed(side) || self.openings[side as usize] != opening {
            return div().into_any_element();
        }
        #[cfg(test)]
        {
            self.side_draws += 1;
        }
        let body = match side {
            Side::Outline => {
                let outline = self
                    .outline
                    .update(cx, |outline, cx| outline.render(environment, window, cx));
                let scale = environment.preferences().scale;
                let height = window.viewport_size().height - px(scale.apply(SLIDEOVER_CHROME));
                let entity = self.outline.clone();
                let pane = div().track_focus(&self.panes[side as usize]);
                escape_first(pane, move |window, cx| {
                    entity.update(cx, |outline, cx| outline.dismiss(window, cx))
                })
                .flex()
                .flex_col()
                .h(height)
                .child(outline)
            }
            Side::Details => {
                let look = Look::details(environment, true);
                let pane = self.details_pane(look, window, cx);
                div().track_focus(&self.panes[side as usize]).child(pane)
            }
        };
        edit_keys(body, cx.weak_entity()).into_any_element()
    }

    /// Takes the width the workspace has now, keeping the keyboard somewhere
    /// that is still drawn.
    pub(super) fn arrange(
        &mut self,
        width: f32,
        scale: InterfaceScale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let layout = Layout::of(width, scale);
        let first = !std::mem::replace(&mut self.arranged, true);
        let was = [Side::Outline, Side::Details].map(|side| self.is_fixed(side));
        self.layout = layout;
        for (side, was) in [Side::Outline, Side::Details].into_iter().zip(was) {
            let lost = was
                && !self.is_fixed(side)
                && self.panes[side as usize].contains_focused(window, cx);
            let arriving = first && side == Side::Outline && !self.is_fixed(side);
            if lost || arriving {
                let opener = self.opener(side).clone();
                window.defer(cx, move |window, cx| opener.focus(window, cx));
            }
            // A pane with a place again has no button: the keyboard on it
            // would leave the page with it.
            if !was && self.is_fixed(side) && self.opener(side).is_focused(window) {
                let pane = self.panes[side as usize].clone();
                window.defer(cx, move |window, cx| pane.focus(window, cx));
            }
        }
        if let Some((side, _)) = self.side
            && self.is_fixed(side)
        {
            let editor = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                let _ = editor.update(cx, |editor, cx| {
                    editor.close_side(window, cx);
                    let pane = editor.panes[side as usize].clone();
                    pane.focus(window, cx);
                });
            });
        }
    }

    /// The panes that fit, side by side.
    pub(super) fn columns(
        &mut self,
        width: f32,
        environment: UiEnvironment,
        gutter: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = Look::item(environment);
        let scale = environment.preferences().scale;
        let rest = match self.layout {
            Layout::Three => ITEM_MIN_WIDTH + DETAILS_WIDTH,
            Layout::Two | Layout::One => ITEM_MIN_WIDTH,
        };
        let outline_width = (width - scale.apply(rest))
            .clamp(scale.apply(OUTLINE_MIN_WIDTH), scale.apply(OUTLINE_WIDTH));
        // The outline first: drawing it drops a selection that is gone.
        let outline = self.is_fixed(Side::Outline).then(|| {
            let outline = self
                .outline
                .update(cx, |outline, cx| outline.render(environment, window, cx));
            div()
                .track_focus(&self.panes[Side::Outline as usize])
                .flex_none()
                .h_full()
                .w(px(outline_width))
                .border_r(px(tokens::border::SEPARATOR))
                .border_color(rgb(look.palette.border))
                .child(outline)
        });
        let item = self.item_pane(look, window, cx);
        let scroll = self.item_scroll.clone();
        let item = div()
            .debug_selector(|| "template-item-pane".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                scroll
                    .bounded(div().id("template-item-scroll"))
                    .size_full()
                    .p(px(gutter))
                    .child(item),
            )
            .children(scroll.indicator("template-item", 0.0, window, cx, environment));
        let details = self.is_fixed(Side::Details).then(|| {
            let look = Look::details(environment, false);
            let details = self.details_pane(look, window, cx);
            let scroll = self.details_scroll.clone();
            div()
                .debug_selector(|| "template-details-pane".into())
                .track_focus(&self.panes[Side::Details as usize])
                .relative()
                .flex_none()
                .h_full()
                .w(px(scale.apply(DETAILS_WIDTH)))
                .bg(rgb(look.palette.surface))
                .border_l(px(tokens::border::SEPARATOR))
                .border_color(rgb(look.palette.border))
                .child(
                    scroll
                        .bounded(div().id("template-details-scroll"))
                        .size_full()
                        .p(px(gutter))
                        .child(details),
                )
                .children(scroll.indicator("template-details", 0.0, window, cx, environment))
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .children(outline)
            .child(item)
            .children(details)
    }

    /// A part of a pane that is scrolled into view when the keyboard arrives
    /// in it.
    pub(super) fn part(
        &mut self,
        selector: &'static str,
        look: Look,
        content: Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let handle = self
            .parts
            .entry(selector)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        let marker = handle.clone();
        let revealed = self.revealed.clone();
        let overlays = self.overlays.clone();
        let scroll = match look.details {
            true => self.details_scroll.handle().clone(),
            false => self.item_scroll.handle().clone(),
        };
        let follow = canvas(
            move |bounds, window, cx| {
                let focused = window.focused(cx);
                if marker.contains_focused(window, cx) && *revealed.borrow() != focused {
                    *revealed.borrow_mut() = focused;
                    if look.slid {
                        overlays.reveal(bounds, window, cx);
                    } else {
                        reveal(scroll.clone(), bounds, window);
                    }
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        content
            .debug_selector(move || selector.into())
            .track_focus(&handle)
            .relative()
            .child(follow)
            .into_any_element()
    }

    /// A labelled text field, and why its text is refused.
    pub(super) fn text_row(
        &mut self,
        row: TextRow,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (state, reason) = self.text_field(row.which, window, cx);
        let field = Field::new(row.selector, row.label, &state, look.environment)
            .placeholder(row.placeholder)
            .on_surface(look.surface());
        let refused = reason.map(|reason| {
            let selector = format!("{}-refused", row.selector);
            look.meta(reason)
                .debug_selector(move || selector)
                .text_color(rgb(look.palette.warning))
        });
        let content = look.stack().child(field).children(refused);
        self.part(row.selector, look, content, cx)
    }
}
