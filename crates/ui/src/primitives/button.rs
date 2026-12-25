//! Ordo's Button Interface.

use std::rc::Rc;

type Activate = Rc<dyn Fn(&mut Window, &mut App)>;

use gpui::{
    AnyView, App, ElementId, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    div, prelude::*, px, rgb, svg,
};

use crate::{
    assets,
    environment::UiEnvironment,
    primitives::{Availability, focus_visible, note},
    tokens,
};

/// How long the pointer rests on a control before its tooltip appears. Ordo
/// owns the delay rather than the base or GPUI default so a test can advance
/// exactly this far and see the tooltip the operator would see.
pub const TOOLTIP_SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// How much a button says about itself before it is pressed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Tone {
    #[default]
    Standard,
    /// The one primary action of a workspace or surface: filled in the
    /// primary color.
    Primary,
    /// An action that is also a standing warning, such as the backup reminder:
    /// warning-colored label, icon, and edge.
    Warning,
    /// An irreversible action, such as permanent deletion: danger-colored
    /// label, icon, and edge, in the same quiet-fill treatment as Warning.
    Danger,
}

impl Tone {
    /// The label and icon color of an available button in this tone.
    pub(crate) fn ink(self, palette: &tokens::Palette) -> u32 {
        match self {
            Tone::Standard => palette.text,
            Tone::Primary => tokens::color::ON_PRIMARY,
            Tone::Warning => palette.warning,
            Tone::Danger => palette.danger,
        }
    }

    /// The edge and fill of an available, non-quiet button in this tone.
    pub(crate) fn edge_and_fill(self, palette: &tokens::Palette) -> (u32, u32) {
        match self {
            Tone::Standard => (palette.border, palette.surface_secondary),
            Tone::Primary => (tokens::color::PRIMARY, tokens::color::PRIMARY),
            Tone::Warning => (palette.warning, palette.surface),
            Tone::Danger => (palette.danger, palette.surface),
        }
    }
}

/// A labeled action.
///
/// The label is always the accessible name, including for an icon-only button,
/// where it also becomes the tooltip. Behavior — focus, Enter/Space activation,
/// and the Button role — comes from the qualified base Button; everything
/// visible here is Ordo's.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    name: Option<SharedString>,
    truncate: bool,
    icon: Option<&'static str>,
    leading_text: Option<SharedString>,
    icon_trailing: bool,
    icon_turn: f32,
    icon_only: bool,
    icon_hidden: bool,
    quiet: bool,
    stretch: bool,
    leading: bool,
    cue_hidden: bool,
    tooltip_off: bool,
    control_height: f32,
    current: bool,
    tone: Tone,
    tooltip: Option<SharedString>,
    availability: Availability,
    environment: UiEnvironment,
    surface: u32,
    on_activate: Option<Activate>,
    focus_handle: Option<gpui::FocusHandle>,
    tab_stop: bool,
}

impl Button {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        environment: UiEnvironment,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            name: None,
            truncate: false,
            icon: None,
            leading_text: None,
            icon_trailing: false,
            icon_turn: 0.0,
            icon_only: false,
            icon_hidden: false,
            current: false,
            tone: Tone::Standard,
            quiet: false,
            stretch: false,
            leading: false,
            cue_hidden: false,
            tooltip_off: false,
            control_height: tokens::density::DEFAULT_CONTROL,
            tooltip: None,
            availability: Availability::default(),
            environment,
            surface: tokens::palette(environment.appearance()).background,
            on_activate: None,
            focus_handle: None,
            tab_stop: true,
        }
    }

    /// The accessible name, when the visible label carries more than the
    /// control's identity. A Select trigger shows `"Language: Cebuano"` but is
    /// named `"Language"`, so its value is announced once, by `aria_value`.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Ellipsizes the visible label instead of letting it paint outside the
    /// control. Truncation is per-context — a title, a file name, and a value
    /// do not shorten the same way — so the owning control asks for it and
    /// bounds the width itself. The accessible name keeps the full text.
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }

    /// One bundled Lucide icon, from [`crate::assets::icon`].
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Keeps the icon's room without drawing it, for a toggle whose check mark
    /// must not change the control's width. Unless the control is stretched, the
    /// room is split between both sides, so the label sits centred while off.
    pub fn icon_hidden(mut self, hidden: bool) -> Self {
        self.icon_hidden = hidden;
        self
    }

    /// A short muted value drawn before the label, such as a Mass item's
    /// number before its title, so the two read as different things. It is
    /// not part of the label, the accessible name or the selector.
    pub fn leading_text(mut self, text: impl Into<SharedString>) -> Self {
        self.leading_text = Some(text.into());
        self
    }

    /// Places the icon after the label. An icon that describes the action
    /// leads; an icon that says a surface opens below this control — a Select
    /// or Menu chevron — trails, pointing where the popup appears. A
    /// Disclosure's chevron is a twisty and keeps the leading edge.
    pub fn icon_trailing(mut self) -> Self {
        self.icon_trailing = true;
        self
    }

    /// Turns the icon by `quarters` of a full turn, clockwise: a disclosure's
    /// chevron turning from closed to open as its content grows.
    pub fn icon_turn(mut self, quarters: f32) -> Self {
        self.icon_turn = quarters;
        self
    }

    /// Renders the icon alone. The label stays the accessible name and becomes
    /// the tooltip, so the control is never nameless.
    pub fn icon_only(mut self) -> Self {
        self.icon_only = true;
        self
    }

    /// Subordinate treatment, for an action that sits inside another control
    /// or beside a primary one: no border and no fill of its own, so it cannot
    /// double an edge its surroundings already draw. `DESIGN.md` keeps a quiet
    /// action subordinate without making it undiscoverable, so hover and press
    /// still answer with the tonal fill.
    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }

    /// Fills the container and puts the content on its leading edge, for a
    /// navigation or list row rather than a discrete action. A centred label
    /// is right for a button the operator aims at; a row is read down a column
    /// with everything else, and reads as ragged unless they share an edge.
    pub fn stretch(mut self) -> Self {
        self.stretch = true;
        self
    }

    /// Keeps the control and its Unavailable Cue at their own widths on the
    /// leading edge, for a column of actions that must share that edge.
    pub fn leading(mut self) -> Self {
        self.leading = true;
        self
    }

    /// Leaves the Unavailable reason to assistive technology. Only for a
    /// surface that already shows that reason in its own words.
    pub fn cue_hidden(mut self) -> Self {
        self.cue_hidden = true;
        self
    }

    /// Overrides the unscaled control height (default
    /// `tokens::density::DEFAULT_CONTROL`), for a surface with its own density
    /// such as the Presenter's `PRESENTER_CONTROL`. Scaled by the Interface
    /// scale like the default.
    pub fn control_height(mut self, height: f32) -> Self {
        self.control_height = height;
        self
    }

    /// Marks the one control in a set the operator is currently on — the rail
    /// destination they are in. It changes nothing visible: the surface that
    /// owns the set draws that, and this is the half of it a screen reader
    /// gets, so the state is never carried by a fill alone.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    /// The button's [`Tone`]. A disabled button is neutral whatever its tone.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Shows no tooltip, for a trigger whose own popup is open: the tooltip
    /// would cover the popup's first entry.
    pub(crate) fn tooltip_off(mut self, off: bool) -> Self {
        self.tooltip_off = off;
        self
    }

    pub fn availability(mut self, availability: Availability) -> Self {
        self.availability = availability;
        self
    }

    /// The color immediately behind the button, which its focus separation ring
    /// has to match. Defaults to the shell's own ground, which is what a
    /// control placed without a container sits on.
    pub fn on_surface(mut self, surface: u32) -> Self {
        self.surface = surface;
        self
    }

    /// Uses a caller-owned focus handle, so the owner can focus this button.
    pub fn track_focus(mut self, focus_handle: &gpui::FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }

    /// Whether Tab stops here. A control the keyboard reaches another way,
    /// inside a list that is one stop, says no.
    pub fn tab_stop(mut self, stop: bool) -> Self {
        self.tab_stop = stop;
        self
    }

    pub fn on_activate(mut self, activate: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_activate = Some(Rc::new(activate));
        self
    }

    /// The tone the button is drawn in. A blocked primary action gives up its
    /// filled look, so it does not read as one that can be taken.
    fn shown_tone(&self) -> Tone {
        let blocked_primary = self.tone == Tone::Primary && !self.availability.is_available();
        if self.availability.is_disabled() || blocked_primary {
            Tone::Standard
        } else {
            self.tone
        }
    }

    /// The control itself, without the explanation that may sit under it. This
    /// is the element that carries the accessible name, role, and action, so it
    /// is also what a semantics test inspects.
    pub(crate) fn control(self) -> gpui_base::Button {
        let palette = tokens::palette(self.environment.appearance());
        let scale = self.environment.preferences().scale;
        let disabled = self.availability.is_disabled();
        // Nothing binds `icon_only()` to `icon()`, and a square with neither a
        // glyph nor a label is a named empty box. The label wins.
        let icon_only = self.icon_only && self.icon.is_some();
        let height = scale.apply(self.control_height);
        let tone = self.shown_tone();
        // In a column of actions the rows look alike, so one that can't be
        // taken gives up its full ink too. Its reason stays under it.
        let muted = self.leading && !self.availability.is_available();
        let ink = if disabled || muted {
            palette.text_muted
        } else {
            tone.ink(&palette)
        };
        let icon_size = scale.apply(tokens::icon::CONTROL_SIZE);
        let label = self.label.clone();
        let name = self.name.clone().unwrap_or_else(|| label.clone());
        // A tooltip may repeat the reason but never carry it alone, so the
        // Unavailable Cue below the control stays the real explanation. A
        // labeled control gets no such repeat: it would cover the Cue. An
        // icon-only control also needs its name here, since nothing on screen
        // spells it.
        let tooltip =
            self.tooltip
                .clone()
                .or_else(|| match (self.availability.reason(), icon_only) {
                    (Some(reason), true) => {
                        Some(format!("{name}. {}. {reason}", Availability::UNAVAILABLE).into())
                    }
                    (Some(_), false) => None,
                    (None, true) => Some(name.clone()),
                    (None, false) => None,
                });
        // Activation is dropped rather than intercepted for both blocked
        // states, so a consequentially blocked action keeps its focus and its
        // name while doing nothing.
        let activate = self
            .availability
            .is_available()
            .then_some(self.on_activate)
            .flatten();

        let glyph = self.icon.map(|icon| {
            svg()
                .debug_selector({
                    let label = label.clone();
                    move || format!("icon-{label}")
                })
                .flex_none()
                .size(px(icon_size))
                .text_color(rgb(ink))
                .data(icon.as_bytes())
                .when(self.icon_hidden, |glyph| glyph.invisible())
                .when(self.icon_turn != 0.0, |glyph| {
                    glyph.with_transformation(gpui::Transformation::rotate(gpui::radians(
                        self.icon_turn * std::f32::consts::FRAC_PI_2,
                    )))
                })
                .into_any_element()
        });
        let text = (!icon_only).then({
            let label = label.clone();
            move || {
                if self.truncate {
                    // The row clips and the label ellipsizes: without both, a
                    // bare text child ignores `max_w` and paints past the box.
                    div().min_w_0().truncate().child(label).into_any_element()
                } else {
                    label.into_any_element()
                }
            }
        });
        let text = text.map(|text| {
            if !muted {
                return text;
            }
            let label = label.clone();
            div()
                .debug_selector(move || format!("muted-{label}"))
                .min_w_0()
                .child(text)
                .into_any_element()
        });
        let lead = (!icon_only)
            .then_some(self.leading_text.clone())
            .flatten()
            .map(|lead| {
                div()
                    .flex_none()
                    .font_weight(gpui::FontWeight::NORMAL)
                    .text_color(rgb(palette.text_muted))
                    .child(lead)
                    .into_any_element()
            });
        let text = match (lead, text) {
            (Some(lead), Some(text)) => Some(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_w_0()
                    .gap(px(scale.apply(tokens::spacing::RELATED)))
                    .child(lead)
                    .child(text)
                    .into_any_element(),
            ),
            (_, text) => text,
        };
        let gap = scale.apply(tokens::spacing::RELATED);
        // A stretched row keeps the room in front, so its labels stay in line.
        let split = self.icon_hidden && !self.stretch && !icon_only && glyph.is_some();
        let contents = if split {
            // With the row's gaps, two halves take what the icon and its gap did.
            let half = || {
                let room = div().flex_none().w(px((icon_size - gap) / 2.0));
                Some(room.into_any_element())
            };
            let label = label.clone();
            let text = text.map(|text| {
                div()
                    .debug_selector(move || format!("centred-{label}"))
                    .min_w_0()
                    .child(text)
                    .into_any_element()
            });
            [half(), text, half()]
        } else if self.icon_trailing {
            [text, glyph, None]
        } else {
            [glyph, text, None]
        };

        gpui_base::Button::new(self.id)
            .when_some(self.focus_handle.as_ref(), |control, handle| {
                control.track_focus(handle)
            })
            // `gpui_base` sets this on whatever handle it tracks.
            .tab_stop(self.tab_stop)
            .debug_selector({
                let label = label.clone();
                move || format!("button-{label}")
            })
            .disabled(disabled)
            .accessibility_label(name)
            .when(self.current, |control| control.aria_selected(true))
            // ponytail: the pinned GPUI exposes no disabled flag to AccessKit
            // (see docs/qualification/GPUI-BASE-T0.3.md), so the blocked state
            // rides the description. Move it to the flag when a revision has one.
            .when_some(self.availability.reason(), |control, reason| {
                control.aria_description(format!("{}. {reason}", Availability::UNAVAILABLE))
            })
            .when_some(activate, |control, activate| {
                control.on_click(move |_, window, cx| activate(window, cx))
            })
            .when_some(tooltip.filter(|_| !self.tooltip_off), |control, tooltip| {
                super::tooltip(control, tooltip, self.environment)
            })
            .flex()
            .flex_row()
            .items_center()
            .when(self.stretch, |control| {
                // `min_w_0` is the half that makes `truncate` bite: a flex item
                // will not shrink below its content without it, so a stretched
                // row painted its label straight past the container it was
                // told to fill.
                control.w_full().min_w_0().justify_start()
            })
            .when(!self.stretch, |control| control.justify_center())
            .gap(px(gap))
            .h(px(height))
            .when(icon_only, |control| control.w(px(height)))
            .when(!icon_only, |control| {
                control.px(px(scale.apply(tokens::spacing::CONTROL_INSET)))
            })
            .rounded(px(scale.apply(tokens::radius::CONTROL)))
            .when(!self.quiet, |control| {
                let (edge, fill) = tone.edge_and_fill(&palette);
                control
                    .border(px(tokens::border::SEPARATOR))
                    .border_color(rgb(edge))
                    .bg(rgb(fill))
            })
            // Only a usable control reacts to the pointer, so hover is itself
            // the cheapest signal that an action is live. Hover strengthens the
            // border and pressing steps the fill to `border`, which is darker
            // on the light appearance and lighter on the dark one — the
            // direction each reads as "pressed".
            //
            // ponytail: DESIGN.md asks for a 120ms transition on both; GPUI has
            // no declarative transition, so these are instant until the motion
            // work in PR 7 gives Ordo somewhere to put one.
            .when(self.availability.is_available(), |control| {
                let quiet = self.quiet;
                control
                    .cursor_pointer()
                    // A quiet control has no border to strengthen, so the fill
                    // it does not otherwise have is what answers the pointer.
                    .hover(move |style| match tone {
                        // A filled or colored edge has nothing stronger to
                        // step to, so the fill answers instead.
                        Tone::Primary => style.opacity(0.9),
                        Tone::Warning | Tone::Danger => style.bg(rgb(palette.surface_secondary)),
                        Tone::Standard if quiet => style.bg(rgb(palette.surface_secondary)),
                        Tone::Standard => style.border_color(rgb(palette.border_strong)),
                    })
                    .active(move |style| match tone {
                        Tone::Primary => style.opacity(0.8),
                        Tone::Warning | Tone::Danger => style.bg(rgb(palette.border)),
                        Tone::Standard => {
                            let style = style.bg(rgb(palette.border));
                            if quiet {
                                style
                            } else {
                                style.border_color(rgb(palette.border_strong))
                            }
                        }
                    })
            })
            // Disabled is neutral and subdued: never warning or danger color.
            .text_color(rgb(ink))
            .text_size(px(scale.apply(tokens::typography::LABEL.size)))
            .when(self.truncate, |control| control.overflow_hidden())
            .children(contents.into_iter().flatten())
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let palette = tokens::palette(self.environment.appearance());
        let scale = self.environment.preferences().scale;
        let environment = self.environment;
        let surface = self.surface;
        let reason = self.availability.reason().cloned();
        let reason = reason.filter(|_| !self.cue_hidden);

        div()
            .flex()
            .flex_col()
            // As wide as its container, so the Cue has a width to wrap in.
            .when(self.leading, |wrapper| wrapper.w_full().items_start())
            // Never wider than the container: a long Unavailable reason wraps
            // under the control instead of widening it past a narrow slot.
            .max_w_full()
            .min_w_0()
            .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
            .child(focus_visible(self.control(), environment, surface))
            // The Unavailable Cue: the word, an icon, and the reason, in the
            // warning color that keeps it from reading as an inert disabled
            // control.
            .when_some(reason, |wrapper, reason| {
                wrapper.child(div().w_full().child(note(
                    assets::icon::TRIANGLE_ALERT,
                    palette.warning,
                    format!("{}. {reason}", Availability::UNAVAILABLE),
                    "control-unavailable",
                    environment,
                )))
            })
    }
}

/// The tooltip's look. With `source`, it draws only while the pointer is over
/// where its element is on this frame (see [`super::tooltip`]).
pub(crate) fn tooltip_view(
    text: SharedString,
    source: Option<super::SourceSlot>,
    environment: UiEnvironment,
    cx: &mut App,
) -> AnyView {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    cx.new(move |_| TooltipView {
        text: text.clone(),
        source: source.clone(),
        palette,
        scale,
    })
    .into()
}

struct TooltipView {
    text: SharedString,
    source: Option<super::SourceSlot>,
    palette: tokens::Palette,
    scale: crate::environment::InterfaceScale,
}

impl TooltipView {
    /// Whether the pointer is over the source element as it was laid out on
    /// this frame. The record is taken, so a frame that did not draw the
    /// source leaves nothing behind for the next one to trust.
    fn over_source(&self, window: &Window) -> bool {
        let Some(source) = &self.source else {
            return true;
        };
        let record = source.borrow().clone();
        record
            .and_then(|record| record.take())
            .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
    }
}

impl TooltipView {
    fn content(&self) -> gpui::Stateful<gpui::Div> {
        div()
            .id("control-tooltip")
            .role(gpui::Role::Tooltip)
            .aria_label(self.text.clone())
            .debug_selector(|| "control-tooltip".into())
            .px(px(self.scale.apply(tokens::spacing::RELATED)))
            .py(px(self.scale.apply(tokens::spacing::RELATED_TIGHT)))
            .rounded(px(self.scale.apply(tokens::radius::CONTROL)))
            .border(px(tokens::border::SEPARATOR))
            .border_color(rgb(self.palette.border))
            .bg(rgb(self.palette.surface))
            .text_color(rgb(self.palette.text))
            .text_size(px(self.scale.apply(tokens::typography::LABEL.size)))
            .child(self.text.clone())
    }
}

impl gpui::Render for TooltipView {
    fn render(&mut self, window: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        // Nothing at all, not even an accessible node, for a stale tooltip.
        if self.over_source(window) {
            self.content().into_any_element()
        } else {
            div().into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::{ResolvedAppearance, UiPreferences};
    use gpui::{
        Context, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, Render, TestAppContext, accesskit,
        canvas, point,
    };
    use std::{
        cell::Cell,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    fn environment() -> UiEnvironment {
        UiEnvironment::new(UiPreferences::default(), ResolvedAppearance::Light)
    }

    struct Harness {
        button: Box<dyn Fn(UiEnvironment) -> Button>,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child((self.button)(environment()))
        }
    }

    fn open(
        cx: &mut TestAppContext,
        button: impl Fn(UiEnvironment) -> Button + 'static,
    ) -> &mut gpui::VisualTestContext {
        cx.update(crate::init).unwrap();
        let (_, cx) = cx.add_window_view(move |_, _| Harness {
            button: Box::new(button),
        });
        cx.run_until_parked();
        cx
    }

    /// Native keyboard activation is a key press, not an action dispatch, so it
    /// has to arrive as the raw pair the platform would send.
    fn press(cx: &mut gpui::VisualTestContext, key: &str) {
        let keystroke = Keystroke::parse(key).expect("a parseable key");
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke });
    }

    /// Two buttons below a spacer whose height the test changes without any
    /// pointer event, as a scroll under a resting pointer does.
    struct Shifted {
        shift: Rc<Cell<f32>>,
    }

    impl Render for Shifted {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().h(px(self.shift.get())))
                .child(Button::new("first", "First", environment()).tooltip("First"))
                .child(Button::new("second", "Second", environment()).tooltip("Second"))
        }
    }

    fn shift(cx: &mut gpui::VisualTestContext, shift: &Cell<f32>, to: f32) {
        shift.set(to);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    /// GPUI keeps the bounds an element had when the pointer came to rest;
    /// Ordo's guard keeps a tooltip from outliving its element moving away.
    #[gpui::test]
    fn a_tooltip_never_outlives_its_element_moving_out_from_under_the_pointer(
        cx: &mut TestAppContext,
    ) {
        cx.update(crate::init).unwrap();
        let shifted = Rc::new(Cell::new(200.0));
        let (_, cx) = cx.add_window_view({
            let shift = shifted.clone();
            move |_, _| Shifted { shift }
        });
        cx.run_until_parked();
        let first = cx.debug_bounds("button-First").expect("renders").center();

        // Shown, then the content moves away under the still pointer.
        cx.simulate_mouse_move(first, None, Modifiers::default());
        cx.executor().advance_clock(TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("control-tooltip").is_some(),
            "shown at rest"
        );
        shift(cx, &shifted, 0.0);
        assert!(
            cx.debug_bounds("control-tooltip").is_none(),
            "a shown tooltip goes when its element moves away"
        );

        // Waiting to show when the content moves: it never appears.
        shift(cx, &shifted, 200.0);
        cx.simulate_mouse_move(first + point(px(1.0), px(0.0)), None, Modifiers::default());
        cx.executor().advance_clock(TOOLTIP_SHOW_DELAY / 2);
        shift(cx, &shifted, 0.0);
        cx.executor().advance_clock(TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("control-tooltip").is_none(),
            "a waiting tooltip does not appear over what moved in"
        );

        // And the guard never stands in the way of the element now there.
        let second = cx.debug_bounds("button-Second").expect("renders").center();
        cx.simulate_mouse_move(second, None, Modifiers::default());
        cx.executor().advance_clock(TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();
        assert!(cx.debug_bounds("control-tooltip").is_some());
    }

    #[gpui::test]
    fn tooltip_node_exposes_its_full_name(cx: &mut gpui::TestAppContext) {
        use gpui::Element;
        let (view, cx) = cx.add_window_view(|_, _| TooltipView {
            text: "Open Inspector".into(),
            source: None,
            palette: tokens::palette(environment().appearance()),
            scale: environment().preferences().scale,
        });
        cx.update(|_, cx| {
            view.update(cx, |view, _| {
                let element = view.content().into_element();
                let mut node = gpui::accesskit::Node::new(element.a11y_role().unwrap());
                element.write_a11y_info(&mut node);
                assert_eq!(node.role(), gpui::Role::Tooltip);
                assert_eq!(node.label(), Some("Open Inspector"));
            })
        });
    }

    #[gpui::test]
    fn a_popup_chevron_trails_its_label_and_an_action_icon_leads(cx: &mut TestAppContext) {
        for trailing in [false, true] {
            let cx = open(cx, move |environment| {
                let button =
                    Button::new("open", "Language", environment).icon(assets::icon::CHEVRON_DOWN);
                if trailing {
                    button.icon_trailing()
                } else {
                    button
                }
            });
            let control = cx.debug_bounds("button-Language").expect("the button");
            let icon = cx.debug_bounds("icon-Language").expect("the icon");
            if trailing {
                assert!(
                    icon.origin.x > control.center().x,
                    "a popup chevron points at where the popup opens"
                );
            } else {
                assert!(
                    icon.origin.x < control.center().x,
                    "an icon that describes the action leads its label"
                );
            }
        }
    }

    struct Toggle {
        on: bool,
    }

    impl Render for Toggle {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let toggle = Button::new("show", "Show archived", environment())
                .icon(assets::icon::CHECK)
                .icon_hidden(!self.on);
            div().size_full().flex().items_start().child(toggle)
        }
    }

    #[gpui::test]
    fn a_toggle_that_is_off_centres_its_label_and_is_as_wide_as_when_on(cx: &mut TestAppContext) {
        cx.update(crate::init).unwrap();
        let (view, cx) = cx.add_window_view(|_, _| Toggle { on: false });
        cx.run_until_parked();
        let off = cx.debug_bounds("button-Show archived").expect("the toggle");
        let label = cx.debug_bounds("centred-Show archived").expect("its label");
        assert!((label.center().x - off.center().x).abs() < px(1.0));

        view.update(cx, |toggle, cx| {
            toggle.on = true;
            cx.notify();
        });
        cx.run_until_parked();
        let on = cx.debug_bounds("button-Show archived").expect("the toggle");
        assert_eq!(on.size.width, off.size.width);
    }

    #[gpui::test]
    fn pointer_and_keyboard_both_activate_an_available_button(cx: &mut TestAppContext) {
        let activations = Rc::new(Cell::new(0));
        let cx = open(cx, {
            let activations = activations.clone();
            move |environment| {
                let activations = activations.clone();
                Button::new("save", "Save", environment)
                    .on_activate(move |_, _| activations.set(activations.get() + 1))
            }
        });

        let bounds = cx.debug_bounds("button-Save").expect("the button renders");
        cx.simulate_click(bounds.center(), Modifiers::default());
        assert_eq!(activations.get(), 1);

        press(cx, "enter");
        press(cx, "space");
        assert_eq!(
            activations.get(),
            3,
            "Enter and Space each activate the focused button once"
        );
    }

    #[gpui::test]
    fn neither_blocked_state_activates_and_only_unavailable_explains_itself(
        cx: &mut TestAppContext,
    ) {
        for availability in [
            Availability::Disabled,
            Availability::unavailable("The Mass has no Celebration yet"),
        ] {
            let activations = Rc::new(Cell::new(0));
            let cx = open(cx, {
                let activations = activations.clone();
                let availability = availability.clone();
                move |environment| {
                    let activations = activations.clone();
                    Button::new("start", "Start", environment)
                        .availability(availability.clone())
                        .on_activate(move |_, _| activations.set(activations.get() + 1))
                }
            });

            let bounds = cx.debug_bounds("button-Start").expect("the button renders");
            cx.simulate_click(bounds.center(), Modifiers::default());

            // The whole point of the two states being distinct: a
            // consequentially blocked action stays reachable and named, so it
            // keeps its focus handle. Only an obviously inapplicable one
            // leaves the tab order. Without this the keyboard half below is
            // vacuous for Disabled, and a regression to `.disabled(true)` for
            // Unavailable would pass unnoticed.
            assert_eq!(
                cx.update(|window, cx| window.focused(cx).is_some()),
                availability.reason().is_some(),
                "{availability:?} must decide focusability, not activation"
            );

            press(cx, "enter");
            press(cx, "space");

            assert_eq!(activations.get(), 0, "{availability:?} must not activate");
            assert_eq!(
                cx.debug_bounds("control-unavailable").is_some(),
                availability.reason().is_some(),
                "only a consequentially blocked action owes a persistent explanation"
            );
        }
    }

    #[gpui::test]
    fn an_unavailable_reason_is_not_covered_by_a_tooltip_repeating_it(cx: &mut TestAppContext) {
        let cx = open(cx, |environment| {
            Button::new("start", "Start", environment)
                .availability(Availability::unavailable("The Mass has no Celebration yet"))
        });
        let bounds = cx.debug_bounds("button-Start").expect("renders");
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.executor().advance_clock(TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();
        assert!(cx.debug_bounds("control-tooltip").is_none());
    }

    #[test]
    fn an_unavailable_primary_action_is_not_filled_as_primary() {
        let button = |availability| {
            Button::new("save", "Save", environment())
                .tone(Tone::Primary)
                .availability(availability)
                .shown_tone()
        };
        assert!(button(Availability::Available) == Tone::Primary);
        assert!(button(Availability::unavailable("Why")) == Tone::Standard);
        assert!(button(Availability::Disabled) == Tone::Standard);
    }

    #[gpui::test]
    fn an_icon_only_button_still_names_itself_on_hover(cx: &mut TestAppContext) {
        let cx = open(cx, |environment| {
            Button::new("more", "More actions", environment)
                .icon(crate::assets::icon::ELLIPSIS)
                .icon_only()
        });

        assert!(
            cx.debug_bounds("control-tooltip").is_none(),
            "a tooltip is not shown before the pointer rests on the control"
        );
        let bounds = cx
            .debug_bounds("button-More actions")
            .expect("the button renders");
        cx.simulate_mouse_move(bounds.center(), None, Modifiers::default());
        cx.executor().advance_clock(TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();

        assert!(
            cx.debug_bounds("control-tooltip").is_some(),
            "an icon-only button names itself through its tooltip"
        );
    }

    /// A column of actions shares one look, so the ones that can't be taken
    /// are told apart by their ink as well as by the reason under them.
    #[gpui::test]
    fn an_unavailable_choice_in_a_column_of_actions_is_drawn_muted(cx: &mut TestAppContext) {
        let cx = open(cx, |environment| {
            Button::new("psalm", "Psalm", environment)
                .quiet()
                .leading()
                .availability(Availability::unavailable("Ordo can't make this yet"))
        });

        assert!(cx.debug_bounds("muted-Psalm").is_some());
        assert!(cx.debug_bounds("control-unavailable").is_some());
    }

    #[gpui::test]
    fn an_available_choice_in_a_column_of_actions_is_drawn_in_full(cx: &mut TestAppContext) {
        let cx = open(cx, |environment| {
            Button::new("song", "Song", environment).quiet().leading()
        });

        assert!(cx.debug_bounds("button-Song").is_some());
        assert!(cx.debug_bounds("muted-Song").is_none());
    }

    /// The accessible node the base Button produces once Ordo has configured
    /// it. `gpui-base`'s own tests cover the base defaults; this covers the
    /// name, description, and action Ordo is responsible for.
    #[gpui::test]
    fn every_availability_keeps_the_name_and_reports_its_own_actions(cx: &mut TestAppContext) {
        type Captured = Arc<Mutex<Vec<accesskit::Node>>>;

        struct Probe {
            captured: Captured,
        }

        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let captured = self.captured.clone();
                canvas(
                    move |_, window, cx| {
                        let nodes = [
                            Availability::Available,
                            Availability::Disabled,
                            Availability::unavailable("No output is connected"),
                        ]
                        .map(|availability| {
                            let element = Button::new("go", "Go Live", environment())
                                .availability(availability)
                                .on_activate(|_, _| {})
                                .control()
                                .render(window, cx)
                                .into_element();
                            // The role is reported separately from the node's
                            // other properties, so both halves are captured.
                            let mut node = accesskit::Node::new(
                                element.a11y_role().expect("the control is exposed"),
                            );
                            element.write_a11y_info(&mut node);
                            node
                        });
                        *captured.lock().unwrap() = nodes.to_vec();
                    },
                    |_, _, _, _| {},
                )
            }
        }

        let captured: Captured = Arc::default();
        let (_, cx) = cx.add_window_view({
            let captured = captured.clone();
            move |_, _| Probe { captured }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let nodes = captured.lock().unwrap();
        let [available, disabled, unavailable] = &nodes[..] else {
            panic!("three nodes are captured");
        };
        for node in [available, disabled, unavailable] {
            assert_eq!(node.role(), accesskit::Role::Button);
            assert_eq!(node.label(), Some("Go Live"));
        }
        assert!(available.supports_action(accesskit::Action::Click));
        assert!(!disabled.supports_action(accesskit::Action::Click));
        assert_eq!(available.description(), None);
        assert_eq!(disabled.description(), None);
        // ponytail: the pinned GPUI has no aria-disabled setter, so the blocked
        // state is only announced as a description; see the note on `control`.
        assert_eq!(
            unavailable.description(),
            Some("Unavailable. No output is connected")
        );
    }
}
