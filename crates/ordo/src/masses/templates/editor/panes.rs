//! The editor's three panes (see [`crate::three_panes`]), and the parts its
//! item and details panes are built of.

use std::collections::BTreeSet;

use gpui::{AnyElement, App, Context, Div, Entity, IntoElement, ParentElement, Styled, WeakEntity};
use gpui::{Window, prelude::*, rgb};
use ui::{overlay::OverlayHost, primitives::field::Field};

use super::{TemplateEditor, fields::Text};
use crate::{
    commands::registry::{EDIT_SESSION_CONTEXT, Redo, Undo},
    mass_structure::Outline,
    three_panes::{Look, PaneOwner, Panes, Widths},
};

/// `DESIGN.md`'s narrowest list, editor and Inspector.
const WIDTHS: Widths = Widths {
    outline: 240.0,
    middle: 520.0,
    details: 300.0,
};

pub(super) fn template_panes(overlays: OverlayHost, cx: &mut App) -> Panes {
    Panes::new("template", "Template details", WIDTHS, overlays, cx)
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

impl PaneOwner for TemplateEditor {
    type Item = domain::mass_planning::TemplateItem;

    fn panes(&self) -> &Panes {
        &self.panes
    }

    fn panes_mut(&mut self) -> &mut Panes {
        &mut self.panes
    }

    fn outline(&self) -> &Entity<Outline<Self::Item>> {
        &self.outline
    }

    fn middle(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.item_pane(look, window, cx).into_any_element()
    }

    fn details(&mut self, look: Look, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.details_pane(look, window, cx).into_any_element()
    }

    fn slideover_keys(body: Div, cx: &mut Context<Self>) -> Div {
        edit_keys(body, cx.weak_entity())
    }

    #[cfg(test)]
    fn drew_side(&mut self) {
        self.side_draws += 1;
    }
}

impl TemplateEditor {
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
