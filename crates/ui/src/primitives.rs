//! Ordo-owned primitive Interfaces.
//!
//! Every primitive wraps the `gpui-base` behavior qualified in
//! `docs/qualification/GPUI-BASE-T0.3.md` and owns all of its own presentation.
//! No `gpui-base` type appears in a signature here, so replacing an adopted
//! behavior stays a change to one wrapper.

pub mod button;
pub mod disclosure;
pub mod field;
pub mod list;
pub mod nav;
pub mod radio;
pub mod record;
pub mod selection;
pub mod text_area;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    Bounds, BoxShadow, IntoElement, ParentElement, Pixels, SharedString, Styled, canvas, div,
    point, prelude::*, px, rgb, svg,
};

use crate::{environment::UiEnvironment, tokens};

/// Whether a control can be used, and why not when it cannot.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum Availability {
    #[default]
    Available,
    /// Obviously inapplicable here: natively disabled, out of the tab order,
    /// neutral subdued styling, and no explanation owed.
    Disabled,
    /// Consequentially blocked: still focusable and named, with activation
    /// suppressed and the reason rendered beside the control. `DESIGN.md`
    /// forbids a hover-only tooltip as the sole explanation, so the reason is
    /// never carried by the tooltip alone.
    Unavailable(SharedString),
}

impl Availability {
    /// The word `DESIGN.md` requires an Unavailable Cue to pair with its icon
    /// and reason, so no caller spells it differently.
    pub const UNAVAILABLE: &str = "Unavailable";

    pub fn unavailable(reason: impl Into<SharedString>) -> Self {
        Self::Unavailable(reason.into())
    }

    pub fn is_available(&self) -> bool {
        *self == Self::Available
    }

    pub fn is_disabled(&self) -> bool {
        *self == Self::Disabled
    }

    pub fn reason(&self) -> Option<&SharedString> {
        match self {
            Self::Unavailable(reason) => Some(reason),
            _ => None,
        }
    }
}

/// The two rings `DESIGN.md` requires, as box shadows so neither layer takes
/// part in layout and focus cannot reflow the control it lands on.
///
/// `surface` is the color immediately outside the control: the separation ring
/// matches it so the focus ring stays distinct on primary, semantic-state,
/// destructive, and informational controls alike. The rings are ordered
/// outermost first, because GPUI paints box shadows in list order and the
/// separation ring has to cover the focus ring's inner half.
///
/// Ordo paints this in every platform mode. `DESIGN.md` allows suppressing
/// operating-system focus indication precisely when the complete Ordo treatment
/// replaces it, and MILESTONES.md's `[MANUAL]` gate asks for the treatment to be
/// *preserved* under Windows High Contrast — a GPU-composited window gets no
/// system repaint to defer to, so standing down would leave no indication at all.
pub fn focus_rings(environment: UiEnvironment, surface: u32) -> Vec<BoxShadow> {
    let scale = environment.preferences().scale;
    let separation = scale.apply(tokens::border::FOCUS_SEPARATION);
    let outer = separation + scale.apply(tokens::border::FOCUS_OUTER);
    let ring = |color: u32, spread: f32| BoxShadow {
        color: rgb(color).into(),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(spread),
        inset: false,
    };
    vec![
        ring(tokens::palette(environment.appearance()).focus, outer),
        ring(surface, separation),
    ]
}

/// Applies the treatment through GPUI's own focus/input modality, so it appears
/// for keyboard navigation and never after pointer activation.
pub fn focus_visible<E: gpui::InteractiveElement>(
    element: E,
    environment: UiEnvironment,
    surface: u32,
) -> E {
    let rings = focus_rings(environment, surface);
    element.focus_visible(move |style| style.shadow(rings))
}

/// Reveals a truncated value's full text on pointer hover, which is half of what
/// `DESIGN.md` requires of every visually truncated value. It is attached
/// unconditionally: measuring whether a given string actually clipped costs a
/// frame and buys nothing, since the tooltip only ever repeats what is already
/// there.
///
/// ponytail: the keyboard half is not available at this pin, which registers
/// tooltips through mouse handlers alone and suppresses them outright under
/// keyboard modality — see the truncation entry under **Pinned platform
/// limitations** in `docs/qualification/GPUI-BASE-T0.3.md`. The full text still
/// reaches AccessKit through the value's accessible name.
pub fn truncated<E: gpui::StatefulInteractiveElement + ParentElement>(
    element: E,
    text: impl Into<SharedString>,
    environment: UiEnvironment,
) -> E {
    tooltip(element, text, environment)
}

/// Where a tooltip's source element was laid out on the frame being drawn.
/// `None` once the tooltip has read it, so a source that was not drawn on a
/// frame (scrolled out, folded away) reads as gone.
pub(crate) type SourceBounds = Rc<Cell<Option<Bounds<Pixels>>>>;

/// The slot a tooltip builder reads its source's lasting record through.
pub(crate) type SourceSlot = Rc<RefCell<Option<SourceBounds>>>;

/// The one way Ordo attaches a tooltip: the shared look and show delay, and a
/// guard against stale tooltips.
///
/// GPUI decides whether a tooltip is shown from where its element was when the
/// pointer came to rest, and keeps those bounds while the tooltip waits and
/// while it is up. When the content scrolls under a still pointer (the wheel
/// during the delay, or the timeline following Preview), that old rectangle
/// still holds the pointer, so the old element's text appears over whatever
/// is there now. Upstream, a wheel event cancels a shown tooltip but not one
/// still waiting.
///
/// So the element also records where it is on every frame, through an
/// invisible layer, and the tooltip draws only while the pointer is over that
/// current rectangle. GPUI still owns showing and hiding, so this can only
/// ever suppress a tooltip, never add one. The record lives in element state,
/// because GPUI keeps the builder from the frame the pointer came to rest and
/// only state keyed to the element reaches that frame's closures.
///
/// ponytail: remove the guard once the pinned GPUI checks hover against the
/// element's current bounds.
pub fn tooltip<E: gpui::StatefulInteractiveElement + ParentElement>(
    element: E,
    text: impl Into<SharedString>,
    environment: UiEnvironment,
) -> E {
    let text = text.into();
    // Filled in during this frame's prepaint with the element's lasting record.
    let slot = SourceSlot::default();
    element
        .tooltip_show_delay(button::TOOLTIP_SHOW_DELAY)
        .tooltip({
            let slot = slot.clone();
            move |_, cx| button::tooltip_view(text.clone(), Some(slot.clone()), environment, cx)
        })
        .child(
            canvas(
                move |bounds, window, cx| {
                    let record = window
                        .use_keyed_state("tooltip-source", cx, |_, _| SourceBounds::default())
                        .read(cx)
                        .clone();
                    record.set(Some(bounds.intersect(&window.content_mask().bounds)));
                    *slot.borrow_mut() = Some(record);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
}

/// The Unavailable Cue on its own, for a reason that belongs under a group of
/// controls rather than under one. The control it blocks keeps the reason for
/// assistive technology and hides its own (`Button::cue_hidden`).
pub fn unavailable_cue(reason: &str, environment: UiEnvironment) -> impl IntoElement {
    note(
        crate::assets::icon::TRIANGLE_ALERT,
        tokens::palette(environment.appearance()).warning,
        format!("{}. {reason}", Availability::UNAVAILABLE),
        "control-unavailable",
        environment,
    )
}

/// A persistent line of explanation beside a control: an icon, then the state
/// word and a short reason. `DESIGN.md` requires the explanation to stay on
/// screen, so no primitive is allowed to reduce one of these to a tooltip.
pub(crate) fn note(
    icon: &'static str,
    color: u32,
    text: String,
    selector: &'static str,
    environment: UiEnvironment,
) -> impl IntoElement {
    let scale = environment.preferences().scale;
    div()
        .debug_selector(move || selector.into())
        .flex()
        .items_center()
        .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
        .text_color(rgb(color))
        .text_size(px(scale.apply(tokens::typography::LABEL.size)))
        // `min_w_0` on the row and the text lets a long reason wrap inside a
        // narrow slot (a slideover footer) instead of widening it past the
        // surface's edge; a bare text flex item never shrinks below its line.
        .min_w_0()
        .child(
            svg()
                .flex_none()
                .size(px(scale.apply(tokens::icon::CONTROL_SIZE)))
                .text_color(rgb(color))
                .data(icon.as_bytes()),
        )
        .child(div().min_w_0().child(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{InterfaceScale, ResolvedAppearance, UiPreferences};

    fn environment(scale: InterfaceScale) -> UiEnvironment {
        UiEnvironment::new(
            UiPreferences {
                scale,
                ..Default::default()
            },
            ResolvedAppearance::Light,
        )
    }

    /// The half of the focus treatment that is observable without a screen:
    /// GPUI exposes no computed style to a test, so the rings themselves are
    /// asserted here and their keyboard-only gating is left to `focus_visible`.
    #[test]
    fn focus_is_two_rings_that_grow_with_interface_scale() {
        let surface = tokens::color::PREPARATION_SURFACE;
        let rings = focus_rings(environment(InterfaceScale::Percent100), surface);

        assert_eq!(rings.len(), 2);
        assert_eq!(rings[0].color, rgb(tokens::color::FOCUS_PREPARATION).into());
        assert_eq!(rings[0].spread_radius, px(4.0));
        assert_eq!(rings[1].color, rgb(surface).into());
        assert_eq!(rings[1].spread_radius, px(2.0));
        for ring in &rings {
            assert_eq!(
                ring.blur_radius,
                px(0.0),
                "a focus ring is a ring, not a glow"
            );
        }

        let enlarged = focus_rings(environment(InterfaceScale::Percent200), surface);
        assert_eq!(enlarged[0].spread_radius, px(8.0));
        assert_eq!(enlarged[1].spread_radius, px(4.0));
    }

    #[test]
    fn focus_uses_the_appearance_that_is_resolved_not_the_preference() {
        let mut dark = environment(InterfaceScale::Percent100);
        dark.apply(crate::environment::EnvironmentChange::EnterPresenter);
        assert_eq!(
            focus_rings(dark, tokens::color::PRESENTER_SURFACE)[0].color,
            rgb(tokens::color::FOCUS_PRESENTER).into()
        );
    }
}
