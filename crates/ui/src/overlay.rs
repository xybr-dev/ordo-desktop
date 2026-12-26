//! The one application overlay layer: dialogs, slideovers, nested slideovers,
//! and toasts.
//!
//! `DESIGN.md` gives every temporary surface one owner, so there is no second
//! stacking system: one [`OverlayHost`] holds the stack, paints the one scrim,
//! and hands each surface its own deferred priority. Focus trapping, Escape,
//! and the input-capturing outside press come from the qualified `gpui-base`
//! `Sheet`; see `docs/qualification/GPUI-BASE-T0.3.md`. Everything visible —
//! names, descriptions, scrim, viewport bounds, layout, and motion — is Ordo's,
//! and so is the Tab policy, because the pin registers a focus trap but leaves
//! enforcing it to the styled façade this crate rejects.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    Anchor, AnyElement, App, Bounds, Context, ElementId, Entity, FocusHandle, IntoElement,
    ParentElement, Pixels, Role, ScrollHandle, SharedString, Styled, Task, Window, deferred, div,
    prelude::*, px, rgb,
};
use gpui_base::{
    ToastManager, ToastOptions, ToastTransitionStatus,
    animation::{ease_in_cubic, ease_out_cubic},
    motion::{Transition, transition},
};

use crate::{FocusNext, FocusPrevious, assets::icon, environment::UiEnvironment, scroll::Scroll};
use crate::{
    primitives::{
        Availability,
        button::{Button, Tone},
        note,
    },
    tokens,
};

/// Below `gpui_base::POPUP_PRIORITY`, because a Select opened *inside* an
/// overlay body has to paint over the surface that owns it, and the operator
/// can only reach a popup on the topmost surface anyway — the scrim captures
/// everything below it.
const OVERLAY_PRIORITY: usize = 20;
/// Above every overlay: a toast confirming what a dialog just did is worth
/// nothing behind that dialog. Still below a popup, which is a live control.
const TOAST_PRIORITY: usize = 50;

/// ponytail: `DESIGN.md` sizes panes but names no dialog or slideover width.
/// These are the first ones; give the caller a builder when one needs another.
const DIALOG_WIDTH: f32 = 480.0;
const SLIDEOVER_WIDTH: f32 = 360.0;
/// A wide surface (the two-column comparison), before the Interface scale.
const WIDE_WIDTH: f32 = 720.0;
/// How much of the warning color tints the second stage of a two-stage
/// footer, over the surface it sits on (the mockup's 12%).
const CONFIRMATION_TINT: f32 = 0.12;
/// A popover's width, before the Interface scale.
const POPOVER_WIDTH: f32 = 320.0;
/// The least height a popover keeps when neither side of its anchor has room,
/// before the scale.
const POPOVER_MIN_HEIGHT: f32 = 120.0;
/// The tallest a popover grows before its body scrolls, before the scale.
const POPOVER_MAX_HEIGHT: f32 = 360.0;
/// The same two for a popover marked [`Overlay::roomy`], before the scale.
const POPOVER_ROOMY_WIDTH: f32 = 420.0;
const POPOVER_ROOMY_HEIGHT: f32 = 480.0;
/// The gap kept between a popover and its anchor, and the window edge.
const POPOVER_GAP: f32 = tokens::spacing::RELATED;

/// How far a dialog sits below its resting place before it settles into the
/// fade, and falls back through on the way out.
///
/// Decision 309: a dialog fades in while rising one spacing step, rather than
/// zooming from `95%` as a web one would, because the pin cannot: GPUI's `Style` carries opacity but no transform, and the base's own
/// effect vocabulary is slide, fade, width, and height for the same reason. A
/// width and height animation would be a real scale, and would also rewrap every
/// line of the body on every frame of it, which is a worse artifact than the
/// flourish is worth. One spacing step of rise is centred, costs the layout
/// nothing — a relative inset is a correction applied after layout — and lands in
/// the same `400ms` on the same easing.
const DIALOG_RISE: f32 = tokens::spacing::RELATED;

/// How far a parent slideover slides back under its child. `DESIGN.md` asks for
/// the parent to recede slightly and for reduced motion to remove it entirely.
const RECESSION: f32 = tokens::spacing::GROUP;

/// How far below its resting place a toast arrives from, and falls back to:
/// `8px`, as `DESIGN.md` gives it (Decision 309). Same limit as
/// [`DIALOG_RISE`]: the pin has no transform, so this is a relative inset.
const TOAST_RISE: f32 = tokens::spacing::RELATED;

/// How long an expiring confirmation stays. Long enough to read a sentence and
/// reach its Undo, short enough not to sit over the timeline.
pub const TOAST_TIMEOUT: Duration = Duration::from_secs(6);
/// The least wait before the toast clock is looked at again: one tick of the
/// coarsest timer, so an early wake-up does not spin.
const TOAST_RECHECK: Duration = Duration::from_millis(16);

/// Cycling Tab inside a trap walks the whole window in the worst case. This is
/// a backstop for a walk that never comes back around to where it started, not
/// a bound on the focus order: giving up puts focus on the surface itself, so
/// containment holds whatever the walk found.
const CONTAINMENT_LIMIT: usize = 100;

/// Which temporary surface a request is. Both are modal and both are rendered
/// by this one host: `DESIGN.md` forbids a standalone slideover owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Surface {
    Dialog,
    Slideover,
    /// Anchored to the bounds of the control that opened it, modal like the
    /// others (focus trapped, Escape and an outside press close it), but it
    /// does not dim the window.
    Popover,
}

/// The window edge a slideover comes in from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edge {
    Left,
    Right,
}

type Body = Rc<dyn Fn(UiEnvironment, &mut Window, &mut App) -> AnyElement>;
type Activate = Rc<dyn Fn(&mut Window, &mut App)>;
/// Answers `true` when the surface stays because its owner is asking first.
type Hold = Rc<dyn Fn(&mut Window, &mut App) -> bool>;
/// Whether a gated primary action can be taken right now, asked every frame.
type Gate = Rc<dyn Fn(&App) -> Availability>;
/// The label of a primary action, asked every frame.
type Name = Rc<dyn Fn(&App) -> SharedString>;

/// One typed request for a temporary surface.
#[derive(Clone)]
pub struct Overlay {
    kind: Surface,
    /// Where a [`Surface::Popover`] attaches, in window coordinates.
    anchor: Option<Bounds<Pixels>>,
    title: SharedString,
    description: Option<SharedString>,
    /// `None` draws no body at all, so a surface that says everything in its
    /// header has no empty band above the footer.
    body: Option<Body>,
    primary: Option<(SharedString, Activate)>,
    /// Set by [`Overlay::primary_named`].
    primary_name: Option<Name>,
    /// Set by [`Overlay::primary_gated`]: the primary's availability, and the
    /// sign that taking it does not close the surface.
    gate: Option<Gate>,
    secondary: Option<(SharedString, Activate)>,
    /// Set by [`Overlay::leading_gated`]: a quiet action at the start of the
    /// footer, with its own availability.
    leading: Option<(SharedString, Gate, Activate)>,
    on_close: Option<Activate>,
    /// Set by [`Overlay::hold_dismissal`].
    hold: Option<Hold>,
    /// Set by [`Overlay::secondary_gated`].
    secondary_gate: Option<Gate>,
    primary_focus: Option<FocusHandle>,
    /// Where a slideover comes in from.
    edge: Edge,
    /// Set by [`Overlay::side_pane`]: its scrim blocks without dimming.
    clear: bool,
    /// Set by [`Overlay::wide`].
    wide: bool,
    /// Set by [`Overlay::own_scroll`].
    own_scroll: bool,
    /// Set by [`Overlay::roomy`].
    roomy: bool,
    /// Set by [`Overlay::back`]: the accessible name of the leading Back
    /// button, which replaces the close control.
    back: Option<SharedString>,
    /// Set by [`Overlay::two_stage`]: replaces the standard footer.
    two_stage: Option<TwoStage>,
    /// Set by [`Overlay::primary_tone`].
    primary_tone: Option<Tone>,
}

impl Overlay {
    pub fn dialog(title: impl Into<SharedString>) -> Self {
        Self::new(Surface::Dialog, title)
    }

    /// A slideover; opening one while another is open nests it, and the parent
    /// keeps its state because nothing about it is torn down.
    pub fn slideover(title: impl Into<SharedString>) -> Self {
        Self::new(Surface::Slideover, title)
    }

    /// A list, outline or Inspector opened for a while as a side pane: a
    /// slideover from its own side of the window, over a clear scrim
    /// (`DESIGN.md`).
    pub fn side_pane(title: impl Into<SharedString>, edge: Edge) -> Self {
        let mut overlay = Self::new(Surface::Slideover, title);
        overlay.edge = edge;
        overlay.clear = true;
        overlay
    }

    /// A popover anchored to `anchor`, the invoker's bounds in window
    /// coordinates. It sits under the anchor, or above it when there is more
    /// room there.
    pub fn popover(title: impl Into<SharedString>, anchor: Bounds<Pixels>) -> Self {
        let mut overlay = Self::new(Surface::Popover, title);
        overlay.anchor = Some(anchor);
        overlay
    }

    fn new(kind: Surface, title: impl Into<SharedString>) -> Self {
        Self {
            kind,
            anchor: None,
            title: title.into(),
            description: None,
            body: None,
            primary: None,
            primary_name: None,
            gate: None,
            secondary: None,
            leading: None,
            on_close: None,
            hold: None,
            secondary_gate: None,
            primary_focus: None,
            edge: Edge::Right,
            clear: false,
            wide: false,
            own_scroll: false,
            roomy: false,
            back: None,
            two_stage: None,
            primary_tone: None,
        }
    }

    /// A wide surface: 720 px before the Interface scale, clamped to the
    /// viewport exactly as every other surface is. Opened over a default
    /// slideover it nests the same way, and the parent recedes as before.
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    /// Gives the body of a slideover all the room between the header and the
    /// footer and leaves the scrolling to it, for one with a part that stays in
    /// view while another scrolls. The body is a flex item that has to grow.
    pub fn own_scroll(mut self) -> Self {
        self.own_scroll = true;
        self
    }

    /// A larger popover, for content such as a picker that should be seen
    /// whole. It changes nothing on the other surfaces.
    pub fn roomy(mut self) -> Self {
        self.roomy = true;
        self
    }

    /// Leads the header with an arrow-left button, named `label` and with the
    /// tooltip "Back", that closes only this surface and returns focus to where
    /// it was in the surface underneath. A Back-led surface has no close
    /// control (Decision 12); Escape still closes it.
    pub fn back(mut self, label: impl Into<SharedString>) -> Self {
        self.back = Some(label.into());
        self
    }

    /// Replaces the footer with the in-place two-stage footer described on
    /// [`TwoStage`]. [`Overlay::primary`], [`Overlay::secondary`] and
    /// [`Overlay::leading_gated`] are not drawn when this is set.
    pub fn two_stage(mut self, stage: TwoStage) -> Self {
        self.two_stage = Some(stage);
        self
    }

    /// The [`Tone`] of the primary action, for a decision that is not the
    /// ordinary kind (`Tone::Danger` for permanent deletion). Unset, the
    /// primary keeps its default look.
    pub fn primary_tone(mut self, tone: Tone) -> Self {
        self.primary_tone = Some(tone);
        self
    }

    /// The accessible description, and the line under the title. `DESIGN.md`
    /// keeps complete text out of a name, so this is where it goes.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Rendered fresh every frame inside the scrolling body, so the caller's
    /// own state drives it exactly as it would anywhere else.
    pub fn body(
        mut self,
        body: impl Fn(UiEnvironment, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.body = Some(Rc::new(body));
        self
    }

    /// The one clear primary action `DESIGN.md` asks each decision surface for.
    /// Taking it closes the surface, because the decision is over.
    pub fn primary(
        mut self,
        label: impl Into<SharedString>,
        activate: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.primary = Some((label.into(), Rc::new(activate)));
        self
    }

    /// A primary action that can be unavailable and that does not close the
    /// surface when taken, for a decision that may be refused (a form whose
    /// save can fail, or that has nothing to save yet). `gate` is asked every
    /// frame; an unavailable primary cannot be activated. The caller closes the
    /// surface itself, with [`OverlayHost::close_top`], once the decision stood.
    pub fn primary_gated(
        mut self,
        label: impl Into<SharedString>,
        gate: impl Fn(&App) -> Availability + 'static,
        activate: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.primary = Some((label.into(), Rc::new(activate)));
        self.gate = Some(Rc::new(gate));
        self
    }

    /// Words the primary action again every frame, for one whose label counts
    /// or names what it is about to do.
    pub fn primary_named(mut self, name: impl Fn(&App) -> SharedString + 'static) -> Self {
        self.primary_name = Some(Rc::new(name));
        self
    }

    /// The subordinate action beside it, quiet rather than hidden.
    pub fn secondary(
        mut self,
        label: impl Into<SharedString>,
        activate: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.secondary = Some((label.into(), Rc::new(activate)));
        self
    }

    /// A secondary action that can be unavailable, for a way out that is shut
    /// while a save is in flight. `gate` is asked every frame; taken, it closes
    /// the surface as [`Overlay::secondary`] does.
    pub fn secondary_gated(
        mut self,
        label: impl Into<SharedString>,
        gate: impl Fn(&App) -> Availability + 'static,
        activate: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.secondary = Some((label.into(), Rc::new(activate)));
        self.secondary_gate = Some(Rc::new(gate));
        self
    }

    /// A quiet action at the start of the footer, away from the decision pair,
    /// for a related action that is not the decision itself (branching a copy
    /// of what the surface edits). Like a gated primary it does not close the
    /// surface when taken: the caller closes it once the action stood.
    pub fn leading_gated(
        mut self,
        label: impl Into<SharedString>,
        gate: impl Fn(&App) -> Availability + 'static,
        activate: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.leading = Some((label.into(), Rc::new(gate), Rc::new(activate)));
        self
    }

    /// Opens with focus on the primary action instead of on the surface, for a
    /// decision whose safe answer is the primary one (a confirmation that
    /// defaults to staying put). The handle is the caller's, so it can also
    /// find the button again.
    pub fn primary_focus(mut self, focus: &FocusHandle) -> Self {
        self.primary_focus = Some(focus.clone());
        self
    }

    /// Asks `hold` before Escape, the scrim, the Close control or Back closes
    /// the surface, for a form that would lose what was typed. The surface
    /// stays when it answers `true`; its owner then closes it with
    /// [`OverlayHost::close`]. The footer's actions are deliberate and do not
    /// ask.
    pub fn hold_dismissal(
        mut self,
        hold: impl Fn(&mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.hold = Some(Rc::new(hold));
        self
    }

    /// Runs however the surface was dismissed — Escape, the scrim, the Close
    /// control, or either action — so a caller has one place to let go.
    pub fn on_close(mut self, on_close: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(on_close));
        self
    }
}

/// Lets content inside a surface take Escape before the surface does, for a
/// popup the content opens and owns (a picker under a form field). `handler`
/// runs first when Escape is pressed anywhere inside `element`; returning
/// `true` means it closed something of its own, and the surface stays. The
/// surface closes on Escape only when every such handler declines.
pub fn escape_first<E: gpui::InteractiveElement>(
    element: E,
    handler: impl Fn(&mut Window, &mut App) -> bool + 'static,
) -> E {
    element.capture_action(move |_: &gpui_base::actions::Cancel, window, cx| {
        if handler(window, cx) {
            cx.stop_propagation();
        }
    })
}

/// Which half of a [`TwoStage`] footer is showing, and what the caller last
/// refused.
struct TwoStageState {
    /// The second stage (the confirmation) is showing.
    confirming: bool,
    /// A refusal sentence shown inside the initial footer.
    refusal: Option<SharedString>,
    /// Focus should return to Ask on the next frame (a refusal arrived while
    /// the confirmation, which held focus, was showing).
    refocus_ask: bool,
}

/// The second stage's words and decision.
#[derive(Clone)]
struct Confirmation {
    lead: SharedString,
    message: SharedString,
    keep: SharedString,
    confirm: SharedString,
    on_confirm: Activate,
}

/// The in-place two-stage footer for an irreversible decision (Decision 11).
///
/// Stage one reads the note, then **Back** (closes the surface, like the
/// header's Back) and **Ask** (the primary). Ask turns the footer, in place,
/// into the confirmation: a warning-tinted row with no card border or shadow
/// (the lead and message beside a warning icon), then **Keep** (focused on
/// entry) and **Confirm** (the Warning tone). Keep, or Escape, returns to stage
/// one with focus back on Ask; Escape in stage one closes the surface as usual.
/// The footer is part of the surface's fixed footer, so it stays reachable
/// while the body scrolls. Build one with [`TwoStage::new`] and hand it to
/// [`Overlay::two_stage`]; keep a clone to call [`TwoStage::set_refusal`] or
/// [`TwoStage::is_confirming`].
#[derive(Clone)]
pub struct TwoStage {
    state: Entity<TwoStageState>,
    note: SharedString,
    back: SharedString,
    ask: SharedString,
    confirmation: Option<Confirmation>,
    /// False for [`TwoStage::without_ask`]: stage one is the note and Back.
    asks: bool,
    /// Runs when the operator keeps things as they are.
    on_keep: Option<Activate>,
    /// Back, Ask, Keep, Confirm, in that order.
    handles: [FocusHandle; 4],
}

impl TwoStage {
    /// Stage one: `note` (a read-only line), the `back` label and the `ask`
    /// label. Give the confirmation with [`TwoStage::confirmation`]; without
    /// one, Ask is not drawn.
    pub fn new(
        note: impl Into<SharedString>,
        back: impl Into<SharedString>,
        ask: impl Into<SharedString>,
        cx: &mut App,
    ) -> Self {
        Self {
            state: cx.new(|_| TwoStageState {
                confirming: false,
                refusal: None,
                refocus_ask: false,
            }),
            note: note.into(),
            back: back.into(),
            ask: ask.into(),
            confirmation: None,
            asks: true,
            on_keep: None,
            handles: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        }
    }

    /// Stage two: the `lead` sentence and `message` beside the warning icon,
    /// the `keep` label (the safe answer, focused on entry) and the `confirm`
    /// label, whose activation calls `on_confirm`. Confirm does not close the
    /// surface: the caller closes it once the decision stood, or calls
    /// [`TwoStage::set_refusal`] when it did not.
    pub fn confirmation(
        mut self,
        lead: impl Into<SharedString>,
        message: impl Into<SharedString>,
        keep: impl Into<SharedString>,
        confirm: impl Into<SharedString>,
        on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.confirmation = Some(Confirmation {
            lead: lead.into(),
            message: message.into(),
            keep: keep.into(),
            confirm: confirm.into(),
            on_confirm: Rc::new(on_confirm),
        });
        self
    }

    /// Runs when Keep, or Escape, takes the confirmation back. A caller that
    /// waits before it acts on Confirm forgets the decision here.
    pub fn on_keep(mut self, on_keep: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_keep = Some(Rc::new(on_keep));
        self
    }

    /// Stage one shows the note and Back only, for a comparison that cannot be
    /// restored (an archived Song's History).
    pub fn without_ask(mut self) -> Self {
        self.asks = false;
        self
    }

    /// The confirmation's lead and message, for a caller that asserts the
    /// sentence the operator is asked (`None` without a confirmation).
    pub fn confirmation_text(&self) -> Option<(SharedString, SharedString)> {
        self.confirmation
            .as_ref()
            .map(|confirmation| (confirmation.lead.clone(), confirmation.message.clone()))
    }

    /// The refusal sentence now shown in the footer, if any.
    pub fn refusal(&self, cx: &App) -> Option<SharedString> {
        self.state.read(cx).refusal.clone()
    }

    /// Whether the confirmation (stage two) is showing.
    pub fn is_confirming(&self, cx: &App) -> bool {
        self.state.read(cx).confirming
    }

    /// Shows (or, with `None`, clears) a refusal sentence inside the footer and
    /// returns it to stage one, which is a usable state: the caller's decision
    /// was refused, so the operator is asked nothing further, may read why, and
    /// may Ask again. Focus returns to Ask on the next frame.
    pub fn set_refusal(&self, refusal: Option<SharedString>, cx: &mut App) {
        self.state.update(cx, |state, cx| {
            if refusal.is_some() {
                state.refocus_ask |= state.confirming;
                state.confirming = false;
            }
            state.refusal = refusal;
            cx.notify();
        });
    }

    /// Back to stage one, as a fresh surface starts.
    fn reset(&self, cx: &mut App) {
        self.state.update(cx, |state, cx| {
            state.confirming = false;
            state.refusal = None;
            state.refocus_ask = false;
            cx.notify();
        });
    }

    /// Ask: into the confirmation, with focus on Keep.
    fn enter(&self, window: &mut Window, cx: &mut App) {
        if self.confirmation.is_none() || !self.asks {
            return;
        }
        self.state.update(cx, |state, cx| {
            state.confirming = true;
            state.refusal = None;
            cx.notify();
        });
        self.handles[2].focus(window, cx);
        window.refresh();
    }

    /// Keep: back to stage one, with focus on Ask.
    fn keep(&self, window: &mut Window, cx: &mut App) {
        self.state.update(cx, |state, cx| {
            state.confirming = false;
            cx.notify();
        });
        self.handles[1].focus(window, cx);
        window.refresh();
        if let Some(on_keep) = &self.on_keep {
            on_keep(window, cx);
        }
    }

    /// Escape in the confirmation acts as Keep; in stage one it is left to
    /// close the surface. Returns whether it was taken.
    fn escape(&self, window: &mut Window, cx: &mut App) -> bool {
        if !self.state.read(cx).confirming {
            return false;
        }
        self.keep(window, cx);
        true
    }
}

/// `over` mixed toward `color` by `amount` (0 to 1), per channel.
pub fn mix(color: u32, over: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let a = f32::from(((color >> shift) & 0xFF) as u8);
        let b = f32::from(((over >> shift) & 0xFF) as u8);
        let mixed = (a * amount + b * (1.0 - amount)).round().clamp(0.0, 255.0);
        (mixed as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// The second stage's fill: a little of the warning color over the surface.
fn confirmation_tint(palette: &tokens::Palette) -> u32 {
    mix(palette.warning, palette.surface, CONFIRMATION_TINT)
}

/// The confirmation's icon-and-message row. It is deliberately not a card: no
/// border, no shadow and no fill of its own, because the footer it sits in is
/// already the tinted surface.
fn confirmation_row(
    confirmation: &Confirmation,
    palette: &tokens::Palette,
    environment: UiEnvironment,
) -> gpui::Div {
    let scale = environment.preferences().scale;
    div()
        .debug_selector(|| "two-stage-message".into())
        .flex()
        .items_start()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .text_color(rgb(palette.text))
        .text_size(px(scale.apply(tokens::typography::LABEL.size)))
        .child(
            gpui::svg()
                .flex_none()
                .size(px(scale.apply(tokens::icon::CONTROL_SIZE)))
                .text_color(rgb(palette.warning))
                .data(icon::TRIANGLE_ALERT.as_bytes()),
        )
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(confirmation.lead.clone()),
                )
                .child(div().child(confirmation.message.clone())),
        )
}

/// Why the gated primary can't be taken, under the actions. The row keeps its
/// line when there is no reason, so the actions don't move as it comes and goes.
fn reason_row(
    reason: Option<SharedString>,
    palette: &tokens::Palette,
    environment: UiEnvironment,
) -> gpui::Div {
    let selector = if reason.is_some() {
        "control-unavailable"
    } else {
        "control-reason-room"
    };
    let text = match &reason {
        Some(reason) => format!("{}. {reason}", Availability::UNAVAILABLE),
        None => Availability::UNAVAILABLE.to_owned(),
    };
    let line = note(
        icon::TRIANGLE_ALERT,
        palette.warning,
        text,
        selector,
        environment,
    );
    div()
        .w_full()
        .flex()
        .justify_end()
        .when(reason.is_none(), |row| row.invisible())
        .child(line)
}

/// The footer container shared by both stages, apart from its fill.
fn footer_frame(palette: &tokens::Palette, environment: UiEnvironment) -> gpui::Div {
    let scale = environment.preferences().scale;
    div()
        .flex_none()
        .flex()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .p(px(scale.apply(tokens::spacing::GROUP)))
        .border_t(px(tokens::border::SEPARATOR))
        .border_color(rgb(palette.border))
}

/// The confirmation stage's footer: the shared frame, stacked, on the warning
/// tint.
fn confirmation_footer(palette: &tokens::Palette, environment: UiEnvironment) -> gpui::Div {
    footer_frame(palette, environment)
        .flex_col()
        .bg(rgb(confirmation_tint(palette)))
}

/// The arrow keys walk a footer's action buttons in order, wrapping; Tab is
/// untouched.
fn walk_actions(
    present: Vec<FocusHandle>,
) -> impl Fn(&gpui::KeyDownEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        let step = match event.keystroke.key.as_str() {
            "left" | "up" => present.len() - 1,
            "right" | "down" => 1,
            _ => return,
        };
        let Some(at) = present.iter().position(|handle| handle.is_focused(window)) else {
            return;
        };
        present[(at + step) % present.len()].focus(window, cx);
        cx.stop_propagation();
    }
}

/// An operator-only bottom-center message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Notice {
    /// Expires on its own, and may carry Undo. Announced politely, because it
    /// reports something the operator just did.
    Confirmation,
    /// Stays until dismissed deliberately. `DESIGN.md` leaves a hazard visibly
    /// owned by the surface that has it, so this interrupts.
    Failure,
}

#[derive(Clone)]
pub struct Toast {
    notice: Notice,
    message: SharedString,
    undo: Option<(SharedString, Activate)>,
}

impl Toast {
    pub fn confirmation(message: impl Into<SharedString>) -> Self {
        Self {
            notice: Notice::Confirmation,
            message: message.into(),
            undo: None,
        }
    }

    pub fn failure(message: impl Into<SharedString>) -> Self {
        Self {
            notice: Notice::Failure,
            message: message.into(),
            undo: None,
        }
    }

    /// One reversal offered with the confirmation it belongs to. A persistent
    /// failure is not undone, so it keeps its Dismiss control instead.
    pub fn undo(
        mut self,
        label: impl Into<SharedString>,
        activate: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.undo = Some((label.into(), Rc::new(activate)));
        self
    }

    fn timeout(&self) -> Option<Duration> {
        match self.notice {
            Notice::Confirmation => Some(TOAST_TIMEOUT),
            Notice::Failure => None,
        }
    }
}

struct Entry {
    id: usize,
    overlay: Overlay,
    /// The trap's own handle, which is also what containment asks about.
    focus: FocusHandle,
    /// Whatever had focus when this opened, which is what closing gives it
    /// back to — the invoker for a first surface, the parent for a nested one.
    invoker: Option<FocusHandle>,
    /// The footer's action buttons: secondary, primary, then the leading
    /// action. The arrow keys walk them in visual order (leading first).
    actions: [FocusHandle; 3],
    scroll: Scroll,
    /// Already closed as far as a caller is concerned, and kept mounted only
    /// while it plays its exit. Its pending removal takes this entry alone, so
    /// a surface opened during that exit is untouched by it.
    closing: bool,
    /// Whether the enter transition has been seeded. `transition` adopts its
    /// first target immediately, so a surface whose first frame asks for 1.0
    /// is simply already there; the first frame has to ask for 0.0 instead.
    entered: std::cell::Cell<bool>,
}

struct Host {
    status: crate::accessibility::StatusAnnouncement,
    entries: Vec<Entry>,
    /// Keyed by message, which is what makes the channel deduplicated: the
    /// same operational change reported twice replaces its own toast rather
    /// than stacking a second copy of it, and a caller whose failure has been
    /// resolved can take it back by the words it posted.
    toasts: ToastManager<SharedString, Toast>,
    /// How tall the stack under each mounted message was the last time it was
    /// drawn — and, by being present at all, that its entrance has been seeded.
    ///
    /// Both exist for the reason [`Entry::entered`] does: `transition` adopts
    /// its first target on the spot, so a toast whose first frame asked for its
    /// resting value would simply be there, and a toast that gained a neighbour
    /// below it would simply be a row higher already. Rendering is the only
    /// place that knows either happened, and it holds the host by shared
    /// reference.
    /// Whether the one scrim is currently drawn, which is what tells the frame
    /// that draws it first to seed its fade rather than adopt it.
    dimmed: Cell<bool>,
    seeded: RefCell<HashMap<SharedString, f32>>,
    /// What each mounted toast measured last frame, which is what makes the
    /// movement above an arriving one exactly as far as the arrival: a toast is
    /// as tall as its own words and its own controls, and no token says how
    /// tall that is. A toast with no measurement yet has never been laid out,
    /// which is what keeps it out of the flow for its first frame.
    heights: RefCell<HashMap<SharedString, f32>>,
    next: usize,
    /// When each confirmation is due to leave, by the clock the manager counts
    /// with.
    due: HashMap<SharedString, Instant>,
    /// The one wake-up waiting for the next thing due. Replacing it cancels
    /// the one before.
    wake: Option<Task<()>>,
    /// How far before its time a timer fires, as Windows' timers can.
    #[cfg(test)]
    early: Duration,
}

impl Host {
    fn empty() -> Self {
        Self {
            status: crate::accessibility::StatusAnnouncement::default(),
            entries: Vec::new(),
            // Ordo draws the motion itself, so the enter duration is zero and a
            // toast is present the moment it is posted. The exit duration is
            // real, because it is also a mounting deadline: it is what keeps a
            // leaving toast on screen long enough to be seen leaving.
            toasts: ToastManager::new(gpui_base::ToastMotion {
                duration: Duration::ZERO,
                exit_duration: Duration::from_millis(
                    tokens::motion::OVERLAY_CLOSE_DURATION_MS.into(),
                ),
                ..Default::default()
            }),
            dimmed: Cell::new(false),
            seeded: RefCell::new(HashMap::new()),
            heights: RefCell::new(HashMap::new()),
            next: 0,
            due: HashMap::new(),
            wake: None,
            #[cfg(test)]
            early: Duration::ZERO,
        }
    }

    /// Move the toast clock, and come back for whatever is due next.
    ///
    /// A platform timer can fire a little before its time, which on Windows
    /// leaves a toast with microseconds still to run. So the next wake-up is
    /// asked for from what is still shown, never taken as done.
    fn sweep(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let advance = self.toasts.advance(now, false);
        for (id, toast) in &advance.removed {
            if toast.notice == Notice::Confirmation {
                self.status.clear(id);
            }
            self.due.remove(id);
            self.seeded.get_mut().remove(id);
            self.heights.get_mut().remove(id);
        }
        if advance.changed {
            cx.notify();
        }
        // An exit ends by unmounting rather than by an input, so it is waited
        // for too.
        let exit = Duration::from_millis(tokens::motion::OVERLAY_CLOSE_DURATION_MS.into());
        let next = self
            .toasts
            .iter()
            .filter_map(|(id, _, status)| {
                if status == ToastTransitionStatus::Ending {
                    return Some(exit);
                }
                let due = self.due.get(id)?;
                Some(due.saturating_duration_since(now).max(TOAST_RECHECK))
            })
            .min();
        #[cfg(test)]
        let next = next.map(|delay| delay.saturating_sub(self.early));
        self.wake = next.map(|delay| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                this.update(cx, |host, cx| host.sweep(cx)).ok();
            })
        });
    }

    fn remove(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.id == id && entry.closing)
        else {
            return;
        };
        self.entries.remove(index);
        cx.notify();
    }
}

/// Moves `body`'s content down by `shift`.
fn scroll_by(body: &ScrollHandle, shift: Pixels, window: &mut Window) {
    let mut offset = body.offset();
    offset.y += shift;
    body.set_offset(offset);
    window.refresh();
}

/// The one overlay layer. Cheap to clone, and keyed state gives a view and the
/// content inside it the same host without either passing it down.
#[derive(Clone)]
pub struct OverlayHost(Entity<Host>);

impl OverlayHost {
    pub fn new(cx: &mut App) -> Self {
        Self(cx.new(|_| Host::empty()))
    }

    /// The same host for every caller that names it, which is how a view and
    /// the content inside it reach one stack without either passing it down.
    pub fn keyed(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Self {
        Self(window.use_keyed_state(id, cx, |_, _| Host::empty()))
    }

    /// Opens a surface, nesting it above whatever is already open.
    pub fn open(&self, overlay: Overlay, window: &mut Window, cx: &mut App) -> usize {
        let invoker = window.focused(cx);
        if let Some(stage) = &overlay.two_stage {
            stage.reset(cx);
        }
        let focus = cx.focus_handle();
        let initial = overlay.primary_focus.clone();
        let actions = [
            cx.focus_handle().tab_stop(true),
            initial
                .clone()
                .unwrap_or_else(|| cx.focus_handle().tab_stop(true)),
            cx.focus_handle().tab_stop(true),
        ];
        let id = self.0.update(cx, |host, cx| {
            let id = host.next;
            host.next += 1;
            host.entries.push(Entry {
                id,
                overlay,
                focus: focus.clone(),
                invoker,
                actions,
                scroll: Scroll::new(),
                closing: false,
                entered: std::cell::Cell::new(false),
            });
            cx.notify();
            id
        });
        focus.focus(window, cx);
        if let Some(initial) = initial {
            initial.focus(window, cx);
        }
        id
    }

    /// How many surfaces are open, not counting one still playing its exit.
    pub fn depth(&self, cx: &App) -> usize {
        self.0
            .read(cx)
            .entries
            .iter()
            .filter(|entry| !entry.closing)
            .count()
    }

    /// The title of the topmost open surface, which is what a caller and a
    /// test both mean by "the overlay".
    pub fn top(&self, cx: &App) -> Option<SharedString> {
        self.0
            .read(cx)
            .entries
            .iter()
            .rev()
            .find(|entry| !entry.closing)
            .map(|entry| entry.overlay.title.clone())
    }

    /// The description line of the topmost open surface, so a test can read
    /// the copy an operator is shown rather than the function that built it.
    pub fn top_description(&self, cx: &App) -> Option<SharedString> {
        self.0
            .read(cx)
            .entries
            .iter()
            .rev()
            .find(|entry| !entry.closing)
            .and_then(|entry| entry.overlay.description.clone())
    }

    /// Replaces the description of an open surface, for a surface whose
    /// subject changed while it stayed open. Does nothing once it has closed.
    pub fn set_description(&self, id: usize, description: impl Into<SharedString>, cx: &mut App) {
        let description = description.into();
        self.0.update(cx, |host, cx| {
            if let Some(entry) = host.entries.iter_mut().find(|entry| entry.id == id) {
                entry.overlay.description = Some(description);
                cx.notify();
            }
        });
    }

    pub fn close_top(&self, window: &mut Window, cx: &mut App) {
        let top = self
            .0
            .read(cx)
            .entries
            .iter()
            .rev()
            .find(|entry| !entry.closing)
            .map(|entry| entry.id);
        if let Some(id) = top {
            self.close(id, window, cx);
        }
    }

    /// Scrolls the body of the topmost open surface the least that shows
    /// `part`, bounds just painted inside that body: for a row or a message the
    /// keyboard or a refusal pointed at.
    pub fn reveal(&self, part: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let host = self.clone();
        window.defer(cx, move |window, cx| {
            let Some(body) = host.body(cx) else {
                return;
            };
            let view = body.bounds();
            let shift = if part.top() < view.top() {
                view.top() - part.top()
            } else if part.bottom() > view.bottom() {
                view.bottom() - part.bottom()
            } else {
                return;
            };
            scroll_by(&body, shift, window);
        });
    }

    /// [`Self::reveal`] for a line the arrow keys came to. One taller than the
    /// body shows the end it was entered from: its last part with
    /// `from_below`, else its first.
    pub fn reveal_line(
        &self,
        part: Bounds<Pixels>,
        from_below: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let host = self.clone();
        window.defer(cx, move |window, cx| {
            let Some(body) = host.body(cx) else {
                return;
            };
            let view = body.bounds();
            if part.size.height <= view.size.height {
                host.reveal(part, window, cx);
                return;
            }
            let shift = if from_below {
                view.bottom() - part.bottom()
            } else {
                view.top() - part.top()
            };
            scroll_by(&body, shift, window);
        });
    }

    /// Moves on through a line taller than the body by most of a page, toward
    /// its end or, with `back`, its start. False once that end shows, and for a
    /// line that fits.
    pub fn page(&self, part: Bounds<Pixels>, back: bool, window: &mut Window, cx: &App) -> bool {
        let Some(body) = self.body(cx) else {
            return false;
        };
        let view = body.bounds();
        let left = if back {
            view.top() - part.top()
        } else {
            part.bottom() - view.bottom()
        };
        if part.size.height <= view.size.height || left <= px(1.0) {
            return false;
        }
        // Part of a page stays, to read on from.
        let page = view.size.height * 0.8;
        let step = if left < page { left } else { page };
        scroll_by(&body, if back { step } else { -step }, window);
        true
    }

    /// The scrolled body of the topmost open surface, for the keys that scroll
    /// a pane shown in one.
    pub fn body(&self, cx: &App) -> Option<ScrollHandle> {
        self.0
            .read(cx)
            .entries
            .iter()
            .rev()
            .find(|entry| !entry.closing)
            .map(|entry| entry.scroll.handle().clone())
    }

    /// Closes the surface [`OverlayHost::open`] returned `id` for, wherever it
    /// sits in the stack; a surface already closing or gone is left alone.
    pub fn close(&self, id: usize, window: &mut Window, cx: &mut App) {
        let closed = self.0.update(cx, |host, cx| {
            let entry = host
                .entries
                .iter_mut()
                .find(|entry| entry.id == id && !entry.closing)?;
            entry.closing = true;
            cx.notify();
            Some((entry.overlay.on_close.clone(), entry.invoker.clone()))
        });
        let Some((on_close, invoker)) = closed else {
            return;
        };
        // `DESIGN.md`: a closed overlay restores focus to its invoker or the
        // nearest surviving relevant entity, which for a nested slideover is
        // the parent that opened it. That happens here rather than at unmount,
        // because this is where the surface stops being the operator's: the
        // window may not spend the exit answering to a surface that is leaving.
        if let Some(invoker) = invoker {
            invoker.focus(window, cx);
        }
        if let Some(on_close) = on_close {
            on_close(window, cx);
        }
        // The exit is played, not skipped, so the surface stays mounted for as
        // long as it takes. Reduced motion removes the wait with the movement.
        let after = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            Duration::from_millis(tokens::motion::OVERLAY_CLOSE_DURATION_MS.into())
        };
        let host = self.0.clone();
        window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(after).await;
                cx.update(|_, cx| {
                    host.update(cx, |host, cx| host.remove(id, cx));
                })
                .ok();
            })
            .detach();
    }

    /// The single polite channel for expected UI transitions. Selection and
    /// focus do not post here; confirmations use this same channel.
    pub fn announce_status(&self, message: impl Into<SharedString>, cx: &mut App) {
        self.0.update(cx, |host, cx| {
            if host.status.announce(message) {
                cx.notify();
            }
        });
    }

    /// Posts a bottom-center message. A confirmation expires on its own; a
    /// failure stays until it is dismissed.
    pub fn notify(&self, toast: Toast, cx: &mut App) {
        let timeout = toast.timeout();
        self.0.update(cx, |host, cx| {
            let id = toast.message.clone();
            if toast.notice == Notice::Confirmation {
                host.status.announce(id.clone());
            }
            let now = cx.background_executor().now();
            match timeout {
                Some(timeout) => host.due.insert(id.clone(), now + timeout),
                None => host.due.remove(&id),
            };
            host.toasts.push(id, toast, ToastOptions { timeout }, now);
            // Mounting and expiring are two passes of the same clock, and the
            // enter duration is zero, so the toast is present by the time its
            // own timer looks at it.
            host.sweep(cx);
            cx.notify();
        });
    }

    /// Takes a message back, for the caller whose failure has been resolved
    /// rather than dismissed. A message names its own toast.
    pub fn dismiss_toast(&self, message: impl Into<SharedString>, cx: &mut App) {
        let id = message.into();
        self.0.update(cx, |host, cx| {
            let now = cx.background_executor().now();
            if host.toasts.dismiss(&id, now) {
                // Dismissing starts the exit; `sweep` keeps it mounted for the
                // length of it and takes it away at the end.
                host.sweep(cx);
                cx.notify();
            }
        });
    }

    /// Takes back every confirmation, for a page the operator leaves: what it
    /// reports, and the Undo it offers, belong to that page. A failure stays
    /// until it is dismissed.
    pub fn dismiss_confirmations(&self, cx: &mut App) {
        self.0.update(cx, |host, cx| {
            let now = cx.background_executor().now();
            let confirmations: Vec<SharedString> = host
                .toasts
                .iter()
                .filter(|(_, toast, _)| toast.notice == Notice::Confirmation)
                .map(|(id, _, _)| id.clone())
                .collect();
            let mut taken = false;
            for id in confirmations {
                taken |= host.toasts.dismiss(&id, now);
            }
            if taken {
                host.sweep(cx);
                cx.notify();
            }
        });
    }

    /// Whether a toast is mounted only for the length of its own exit.
    fn leaving(&self, message: &SharedString, cx: &App) -> bool {
        self.0
            .read(cx)
            .toasts
            .iter()
            .any(|(id, _, status)| id == message && status == ToastTransitionStatus::Ending)
    }

    pub fn toasts(&self, cx: &App) -> Vec<SharedString> {
        self.0
            .read(cx)
            .toasts
            .iter()
            .map(|(_, toast, _)| toast.message.clone())
            .collect()
    }

    /// Every temporary surface this window owns, in one element. A view renders
    /// this once, last, and nothing else stacks anything.
    /// Mount beside the workspace region root, never inside it: focused modal
    /// actions must not bubble into the workspace F6 cycle.
    pub fn layer(
        &self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement + use<> {
        let entries: Vec<_> = self
            .0
            .read(cx)
            .entries
            .iter()
            .map(|entry| (entry.id, entry.closing))
            .collect();
        // The surface that owns the operator is the topmost one that is not
        // already leaving. A surface playing its exit owns nothing: it holds no
        // scrim, traps no focus, and answers no key, because `DESIGN.md` will
        // not let motion delay the next input.
        let open = entries.iter().rposition(|(_, closing)| !closing);
        let surfaces: Vec<_> = entries
            .iter()
            .enumerate()
            .filter_map(|(index, &(id, _))| {
                self.surface(id, index, Some(index) == open, environment, window, cx)
            })
            .collect();
        div()
            .child(self.0.read(cx).status.render())
            .children(self.scrim(open, environment, window, cx))
            .children(surfaces)
            .children(self.toast_stack(environment, window, cx))
    }

    fn surface(
        &self,
        id: usize,
        index: usize,
        top: bool,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let host = self.0.read(cx);
        let entry = host.entries.iter().find(|entry| entry.id == id)?;
        // A surface with an open surface above it is the one that recedes; a
        // surface with only a leaving one above it has the operator back.
        let covered = host.entries[index + 1..].iter().any(|entry| !entry.closing);
        let (overlay, focus, actions, scroll, closing) = (
            entry.overlay.clone(),
            entry.focus.clone(),
            entry.actions.clone(),
            entry.scroll.clone(),
            entry.closing,
        );
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let viewport = window.viewport_size();
        let gutter = scale.apply(tokens::density::WORKSPACE_GUTTER_WIDE);

        // Enter is fast-start/slow-finish and exit accelerates, per `DESIGN.md`.
        //
        // ponytail: the `easing` token names a CSS cubic bezier and the pin
        // ships no bezier sampler, so these two cubics stand in for it. Swap in
        // a sampler if a surface ever has to match a bezier exactly.
        let duration = Duration::from_millis(if closing {
            tokens::motion::OVERLAY_CLOSE_DURATION_MS
        } else {
            tokens::motion::OVERLAY_OPEN_DURATION_MS
        } as u64);
        let policy = Transition::new(duration).ease(if closing {
            ease_in_cubic
        } else {
            ease_out_cubic
        });
        // The first frame seeds the transition where the surface starts, because
        // `transition` adopts its first target on the spot and a surface that
        // asked for 1.0 first would simply be there already.
        if !entry.entered.replace(true) {
            let _: f32 = transition(
                (ElementId::from(("ordo-overlay", id)), "progress"),
                0.0,
                Transition::new(Duration::ZERO),
                window,
                cx,
            );
        }
        // Retargeting samples the value it is at, so a surface reversed
        // mid-flight turns around from where it is instead of jumping.
        // `transition` also collapses to the target under reduced motion, which
        // is what removes the movement rather than merely shortening it.
        let progress: f32 = transition(
            (ElementId::from(("ordo-overlay", id)), "progress"),
            if closing { 0.0 } else { 1.0 },
            policy,
            window,
            cx,
        );
        let recession: f32 = if cx.reduce_motion() {
            0.0
        } else {
            transition(
                (ElementId::from(("ordo-overlay", id)), "recession"),
                if covered { scale.apply(RECESSION) } else { 0.0 },
                Transition::new(Duration::from_millis(
                    tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
                )),
                window,
                cx,
            )
        };

        // A refusal that arrived while the confirmation held focus unmounted
        // that focus; Ask is what the operator is on again, once it is drawn.
        if let Some(stage) = overlay.two_stage.clone().filter(|_| top) {
            let refocus = stage
                .state
                .update(cx, |state, _| std::mem::take(&mut state.refocus_ask));
            if refocus {
                let ask = stage.handles[1].clone();
                window.defer(cx, move |window, cx| ask.focus(window, cx));
            }
        }

        let width = match overlay.kind {
            _ if overlay.wide && overlay.kind != Surface::Popover => scale.apply(WIDE_WIDTH),
            Surface::Dialog => scale.apply(DIALOG_WIDTH),
            Surface::Slideover => scale.apply(SLIDEOVER_WIDTH),
            Surface::Popover if overlay.roomy => scale.apply(POPOVER_ROOMY_WIDTH),
            Surface::Popover => scale.apply(POPOVER_WIDTH),
        }
        .min(f32::from(viewport.width) - 2.0 * gutter)
        .max(0.0);
        let mut height = (f32::from(viewport.height) - 2.0 * gutter).max(0.0);
        // A popover flips by hand: `anchored`'s own switch mirrors about the
        // same point and would land on top of the invoker, so the side is
        // chosen here from the room each side has, and `anchored` places and
        // snaps the card to the window.
        let gap = scale.apply(POPOVER_GAP);
        let placement = overlay
            .anchor
            .filter(|_| overlay.kind == Surface::Popover)
            .map(|bounds| {
                let below = f32::from(viewport.height) - f32::from(bounds.bottom()) - 2.0 * gap;
                let above = f32::from(bounds.top()) - 2.0 * gap;
                let wanted = scale.apply(if overlay.roomy {
                    POPOVER_ROOMY_HEIGHT
                } else {
                    POPOVER_MAX_HEIGHT
                });
                let flip = below < wanted && above > below;
                // Never squeezed below a usable height, even when neither side
                // has room: the card then overlaps the window edge and snaps.
                let floor = scale.apply(POPOVER_MIN_HEIGHT).min(wanted);
                // An anchor scrolled out of sight can report more room than
                // the window has.
                height = (if flip { above } else { below })
                    .clamp(floor, wanted)
                    .min(height);
                (bounds, flip)
            });

        // The body measures from its own content and shrinks from there, so a
        // dialog is as tall as what it holds up to the viewport. `flex_1` and a
        // `size_full` scroller both measure zero instead, which left the
        // surface exactly its header plus its footer.
        // A slideover keeps its empty body: it is what holds the footer down.
        let filled = overlay.body.clone().or_else(|| {
            (overlay.kind != Surface::Dialog)
                .then(|| Rc::new(|_, _: &mut Window, _: &mut App| div().into_any_element()) as Body)
        });
        let body = filled.map(|filled| {
            if overlay.own_scroll {
                let title = overlay.title.clone();
                return div()
                    .debug_selector(move || format!("overlay-body-{title}"))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .p(px(scale.apply(tokens::spacing::GROUP)))
                    .child(filled(environment, window, cx));
            }
            div()
                .relative()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    scroll
                        .bounded(div().id(("overlay-body", id)).debug_selector({
                            let title = overlay.title.clone();
                            move || format!("overlay-body-{title}")
                        }))
                        .w_full()
                        .min_h_0()
                        .p(px(scale.apply(tokens::spacing::GROUP)))
                        .child(filled(environment, window, cx)),
                )
                // The body is the square middle of the surface: the rounded corners
                // belong to the header and the footer, so the track is not inset.
                .children(scroll.indicator(
                    &format!("overlay-body-{}", overlay.title),
                    0.0,
                    window,
                    cx,
                    environment,
                ))
        });

        let close = self.closer(id);
        // The card is the only occluding part: a centring wrapper that took
        // presses would be a second, invisible scrim covering the whole
        // viewport, and the real one would never see the press that dismisses.
        let card = semantics(&overlay, id, !closing);
        // Escape in the confirmation is Keep, not a close; a further Escape
        // (now in stage one) closes the surface like any other.
        let card = match overlay.two_stage.clone() {
            Some(stage) => escape_first(card, move |window, cx| stage.escape(window, cx)),
            None => card,
        };
        let card = card
            .flex()
            .flex_col()
            .w(px(width))
            .max_h(px(height))
            .when(overlay.kind == Surface::Slideover, |d| d.h(px(height)))
            .opacity(progress)
            .bg(rgb(palette.surface))
            // The body inherits the operator size in every host: header,
            // footer, and controls all carry explicit sizes, while bare body
            // content would otherwise fall back to the pin's fixed default
            // wherever the host root sets none (as `ui-lab` does not).
            .text_size(px(scale.apply(tokens::typography::BODY.size)))
            .border_1()
            .border_color(rgb(palette.border_strong))
            .rounded(px(scale.apply(tokens::radius::OVERLAY)))
            .shadow(vec![tokens::elevation::overlay(
                environment.appearance(),
                scale,
            )])
            // A dialog rises into place as it fades in and falls back through as
            // it fades out; the easing either way is `progress`'s own, so the two
            // halves cannot drift apart. See [`DIALOG_RISE`].
            .when(overlay.kind == Surface::Dialog, |d| {
                d.top(px((1.0 - progress) * scale.apply(DIALOG_RISE)))
            })
            .children(
                (overlay.kind != Surface::Popover).then(|| self.header(&overlay, id, environment)),
            )
            .children(body)
            .children(self.footer(&overlay, id, &actions, environment, cx));
        let surface = div()
            .absolute()
            .map(|d| match overlay.kind {
                // Centred; the card inside carries the rise, so the box it is
                // centred in never moves.
                Surface::Dialog => d
                    .top(px(gutter))
                    .bottom(px(gutter))
                    .left_0()
                    .right_0()
                    .flex()
                    .items_center()
                    .justify_center(),
                // Advances from its edge, and slides back under its child by the
                // recession that child's arrival earned.
                Surface::Slideover => {
                    // Measured inward from that edge, so entering is a negative
                    // offset that starts the surface clear of it, and receding a
                    // positive one that slides it back under its child.
                    let inset = px(gutter + recession - (1.0 - progress) * (width + gutter));
                    let d = d.top(px(gutter)).h(px(height));
                    match overlay.edge {
                        Edge::Left => d.left(inset),
                        Edge::Right => d.right(inset),
                    }
                }
                // Positioned by `anchored` below; the box itself has no extent.
                Surface::Popover => d.top_0().left_0(),
            })
            .map(|d| match placement {
                Some((bounds, flip)) => d.child(
                    gpui::anchored()
                        .anchor(if flip {
                            Anchor::BottomLeft
                        } else {
                            Anchor::TopLeft
                        })
                        .position(if flip {
                            gpui::point(bounds.left(), bounds.top() - px(gap))
                        } else {
                            gpui::point(bounds.left(), bounds.bottom() + px(gap))
                        })
                        .snap_to_window_with_margin(px(gap))
                        .child(card),
                ),
                None => d.child(card),
            });

        // Only the surface that owns the operator is a modal: it is the one that
        // takes the press landing outside it and the one that holds the pointer
        // away from everything behind. A surface under one of those, or playing
        // its own exit, keeps its shape and its element identity — the controls
        // inside it hold their state, and their focus handles with it — and
        // gives up every claim on the window.
        let sheet = gpui_base::Sheet::new(cx)
            .focus_handle(focus.clone())
            .overlay_closable(top)
            .overlay_interactive(top)
            // The dim is the layer's, drawn once for the whole stack; what this
            // one adds is the capture that stops a press outside the surface
            // before it reaches whatever it landed on.
            .overlay(
                div()
                    .absolute()
                    .inset_0()
                    .when(top, |capture| capture.occlude())
                    .into_any_element(),
            )
            .on_close({
                let close = close.clone();
                move |_, window, cx| close(window, cx)
            })
            .surface(surface);

        Some(
            div()
                .id(("ordo-overlay", id))
                // The pin registers a focus trap but leaves enforcing it to the
                // styled façade Ordo rejects, so Tab containment is Ordo's.
                .on_action({
                    let focus = focus.clone();
                    move |_: &FocusNext, window, cx| contain(&focus, false, window, cx)
                })
                .on_action(move |_: &FocusPrevious, window, cx| contain(&focus, true, window, cx))
                .child(deferred(sheet).with_priority(card_priority(index)))
                .into_any_element(),
        )
    }

    /// Whether any open surface asks for the dim. A popover never does, and a
    /// side pane's scrim is clear.
    fn dims(&self, cx: &App) -> bool {
        let mut entries = self.0.read(cx).entries.iter();
        entries.any(|entry| {
            !entry.closing && entry.overlay.kind != Surface::Popover && !entry.overlay.clear
        })
    }

    /// The one dim, for the whole stack.
    ///
    /// `DESIGN.md` gives every overlay and its scrim one application-owned
    /// layer and says surfaces do not grow more dramatic with nesting, so the
    /// dim is drawn once rather than once per surface: three nested slideovers
    /// are behind the same `0.45`, not behind `0.83` of it. It fades in when
    /// the first surface opens and out when the last one leaves, which is why
    /// it is the layer's and not any one surface's.
    ///
    /// It gives the scrim the first pointer event too, and that is not only
    /// about the click: a control under an overlay must not light up under the
    /// pointer or lend it a cursor either, or the surface reads as something
    /// the operator can reach past. `occlude` stops the hit test, which settles
    /// all three at once — and it is dropped the moment the last surface starts
    /// leaving, because a dim that is on its way out may not hold the window.
    fn scrim(
        &self,
        open: Option<usize>,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let dims = self.dims(cx);
        let host = self.0.read(cx);
        if host
            .entries
            .iter()
            .all(|entry| entry.overlay.kind == Surface::Popover)
        {
            host.dimmed.set(false);
            return None;
        }
        // The same first-frame seed every surface needs: `transition` adopts
        // its first target on the spot, so a dim that asked for 0.45 first
        // would simply be there.
        if !host.dimmed.replace(true) {
            let _: f32 = transition(
                "ordo-overlay-scrim",
                0.0,
                Transition::new(Duration::ZERO),
                window,
                cx,
            );
        }
        let progress: f32 = transition(
            "ordo-overlay-scrim",
            if dims { 1.0 } else { 0.0 },
            Transition::new(Duration::from_millis(if dims {
                tokens::motion::OVERLAY_OPEN_DURATION_MS.into()
            } else {
                tokens::motion::OVERLAY_CLOSE_DURATION_MS.into()
            }))
            .ease(if dims { ease_out_cubic } else { ease_in_cubic }),
            window,
            cx,
        );
        let _ = environment;
        Some(
            deferred(anchor(
                window_box(window)
                    .debug_selector(|| "overlay-scrim".into())
                    .when(open.is_some(), |scrim| scrim.occlude())
                    .bg(tokens::elevation::scrim(progress)),
            ))
            // Directly under the surface that owns the operator, and over every
            // surface behind it.
            .with_priority(OVERLAY_PRIORITY + 2 * open.unwrap_or(0))
            .into_any_element(),
        )
    }

    fn closer(&self, id: usize) -> Activate {
        let host = self.clone();
        Rc::new(move |window, cx| {
            let hold = host.hold_of(id, cx);
            if !hold.is_some_and(|hold| hold(window, cx)) {
                host.close(id, window, cx);
            }
        })
    }

    /// The question a surface that is still open asks before it is dismissed.
    fn hold_of(&self, id: usize, cx: &App) -> Option<Hold> {
        let entries = self.0.read(cx).entries.iter();
        let mut open = entries.filter(|entry| entry.id == id && !entry.closing);
        open.next().and_then(|entry| entry.overlay.hold.clone())
    }

    /// Takes the decision the surface was asking for, and closes it.
    ///
    /// A control on a card playing its exit is a picture of a control: the card
    /// stays mounted and hit-testable for the length of the exit, and opacity
    /// gates neither. Both halves are guarded together and once, because a
    /// decision taken twice is the delete run twice — `close` already refuses
    /// the second call, and it is the half that was never the damage.
    fn take(&self, id: usize, activate: Activate) -> Activate {
        let host = self.clone();
        Rc::new(move |window, cx| {
            if !host.holding(id, cx) {
                return;
            }
            activate(window, cx);
            host.close(id, window, cx);
        })
    }

    /// [`Self::take`] without the close: the caller decides whether the
    /// decision stood. Still refused while the surface is only leaving.
    /// The gate is asked again at activation, not trusted from the last paint.
    fn guarded(&self, id: usize, gate: Gate, activate: Activate) -> Activate {
        let host = self.clone();
        Rc::new(move |window, cx| {
            if host.holding(id, cx) && gate(cx).is_available() {
                activate(window, cx);
            }
        })
    }

    /// Whether a surface is still the operator's, rather than mounted only for
    /// the length of its own exit.
    fn holding(&self, id: usize, cx: &App) -> bool {
        self.0
            .read(cx)
            .entries
            .iter()
            .any(|entry| entry.id == id && !entry.closing)
    }

    /// A slideover closes from a quiet ✕ at the start of its own header,
    /// before its title (Decision 299), which makes it the first stop after
    /// the surface itself. A dialog keeps its close at the trailing end, where
    /// its title reads first.
    fn header(&self, overlay: &Overlay, id: usize, environment: UiEnvironment) -> impl IntoElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let close = self.closer(id);
        let leads = overlay.kind == Surface::Slideover;
        let name = format!("Close {}", overlay.title);
        let close = Button::new(("overlay-close", id), "Close", environment)
            .name(name.clone())
            .tooltip(format!("{name} (Esc)"))
            .icon(icon::X)
            .icon_only()
            .quiet()
            .on_surface(palette.surface)
            .on_activate(move |window, cx| close(window, cx));
        let title = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
            .child(
                div()
                    .text_size(px(scale.apply(tokens::typography::TITLE.size)))
                    .child(overlay.title.clone()),
            )
            .children(overlay.description.clone().map(|text| {
                div()
                    .text_color(rgb(palette.text_muted))
                    .text_size(px(scale.apply(tokens::typography::LABEL.size)))
                    .child(text)
            }));
        // A Back-led surface has no close control (Decision 12): Back, Escape
        // and the scrim are its ways out.
        let back = overlay.back.clone().map(|label| {
            let leave = self.closer(id);
            Button::new(("overlay-back", id), label, environment)
                .tooltip("Back")
                .icon(icon::ARROW_LEFT)
                .icon_only()
                .quiet()
                .on_surface(palette.surface)
                .on_activate(move |window, cx| leave(window, cx))
        });
        let (before, after) = match (back, leads) {
            (Some(back), _) => (Some(back), None),
            (None, true) => (Some(close), None),
            (None, false) => (None, Some(close)),
        };
        div()
            .flex_none()
            .flex()
            .items_start()
            .gap(px(scale.apply(tokens::spacing::RELATED)))
            .p(px(scale.apply(tokens::spacing::GROUP)))
            // With no body the footer's own divider is the only one needed.
            .when(
                overlay.body.is_some() || overlay.kind != Surface::Dialog,
                |d| d.border_b(px(tokens::border::SEPARATOR)),
            )
            .border_color(rgb(palette.border))
            .children(before)
            .child(title)
            .children(after)
    }

    /// The footer exists only where there is a decision to take; a slideover
    /// that only shows something has none.
    fn footer(
        &self,
        overlay: &Overlay,
        id: usize,
        actions: &[FocusHandle; 3],
        environment: UiEnvironment,
        cx: &App,
    ) -> Option<AnyElement> {
        if let Some(stage) = &overlay.two_stage {
            return Some(self.two_stage_footer(stage, id, environment, cx));
        }
        if overlay.primary.is_none() && overlay.secondary.is_none() && overlay.leading.is_none() {
            return None;
        }
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        // An action ends the decision, so taking either one also closes the
        // surface — which is what runs `on_close` exactly once, whichever way
        // the operator leaves.
        let action = |slot: Option<(SharedString, Activate)>, quiet: bool| {
            slot.map(|(label, activate)| {
                // A gated primary is asked whether it may be taken, and when
                // taken leaves the surface to its caller.
                let gate = (!quiet).then(|| overlay.gate.clone()).flatten();
                let shut = quiet.then(|| overlay.secondary_gate.clone()).flatten();
                let asked = gate.as_ref().or(shut.as_ref());
                let availability = asked.map_or(Availability::Available, |g| g(cx));
                let take = match (gate.clone(), shut) {
                    (Some(gate), _) => self.guarded(id, gate, activate),
                    (None, Some(shut)) => self.guarded(id, shut, self.take(id, activate)),
                    (None, None) => self.take(id, activate),
                };
                let tracked = actions[usize::from(!quiet)].clone();
                Button::new(
                    (
                        if quiet {
                            "overlay-secondary"
                        } else {
                            "overlay-primary"
                        },
                        id,
                    ),
                    label,
                    environment,
                )
                .when(quiet, Button::quiet)
                .when_some(overlay.primary_tone.filter(|_| !quiet), Button::tone)
                .availability(availability)
                // A gated primary's reason has a row of its own below.
                .when(gate.is_some(), Button::cue_hidden)
                .track_focus(&tracked)
                .on_surface(palette.surface)
                .on_activate(move |window, cx| take(window, cx))
            })
        };
        let reason = overlay.gate.as_ref().map(|gate| gate(cx).reason().cloned());
        let present: Vec<FocusHandle> = [
            overlay.leading.is_some().then(|| actions[2].clone()),
            overlay.secondary.is_some().then(|| actions[0].clone()),
            overlay.primary.is_some().then(|| actions[1].clone()),
        ]
        .into_iter()
        .flatten()
        .collect();
        Some(
            div()
                .id(("overlay-actions", id))
                // The arrow keys walk the action buttons, wrapping; Tab is
                // untouched.
                .on_key_down(walk_actions(present))
                .flex_none()
                .flex()
                // A leading action takes a row of its own, where its
                // Unavailable reason can wrap; the other actions wrap below it,
                // still at the trailing end. The three never fit one row of a
                // slideover side by side.
                .flex_wrap()
                .justify_end()
                .gap(px(scale.apply(tokens::spacing::RELATED)))
                .p(px(scale.apply(tokens::spacing::GROUP)))
                .border_t(px(tokens::border::SEPARATOR))
                .border_color(rgb(palette.border))
                .when_some(
                    overlay.leading.clone(),
                    |footer, (label, gate, activate)| {
                        let availability = gate(cx);
                        // The reason row below says a shared reason once.
                        let said = availability.reason().is_some()
                            && reason.clone().flatten().as_ref() == availability.reason();
                        let take = self.guarded(id, gate, activate);
                        let leading_focus = actions[2].clone();
                        footer.child(
                            div().w_full().flex().flex_col().items_start().child(
                                Button::new(("overlay-leading", id), label, environment)
                                    .quiet()
                                    .availability(availability)
                                    .when(said, Button::cue_hidden)
                                    .track_focus(&leading_focus)
                                    .on_surface(palette.surface)
                                    .on_activate(move |window, cx| take(window, cx)),
                            ),
                        )
                    },
                )
                .children(action(overlay.secondary.clone(), true))
                .children(action(
                    overlay.primary.clone().map(|(label, activate)| {
                        let named = overlay.primary_name.as_ref().map(|name| name(cx));
                        (named.unwrap_or(label), activate)
                    }),
                    false,
                ))
                .when_some(reason, |footer, reason| {
                    footer.child(reason_row(reason, &palette, environment))
                })
                .into_any_element(),
        )
    }

    /// The two-stage footer: stage one (note, Back, Ask) or, in place of it,
    /// the confirmation (message, Keep, Confirm). See [`TwoStage`].
    fn two_stage_footer(
        &self,
        stage: &TwoStage,
        id: usize,
        environment: UiEnvironment,
        cx: &App,
    ) -> AnyElement {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let (confirming, refusal) = {
            let state = stage.state.read(cx);
            (state.confirming, state.refusal.clone())
        };
        let [back_focus, ask_focus, keep_focus, confirm_focus] = stage.handles.clone();
        // A control on a card playing its exit is a picture of one.
        let host = self.clone();
        let live = move |act: Activate| -> Activate {
            let host = host.clone();
            Rc::new(move |window, cx| {
                if host.holding(id, cx) {
                    act(window, cx);
                }
            })
        };
        match stage
            .confirmation
            .clone()
            .filter(|_| confirming && stage.asks)
        {
            Some(confirmation) => {
                let keep = {
                    let stage = stage.clone();
                    live(Rc::new(move |window, cx| stage.keep(window, cx)))
                };
                let confirm = {
                    let on_confirm = confirmation.on_confirm.clone();
                    live(Rc::new(move |window, cx| on_confirm(window, cx)))
                };
                confirmation_footer(&palette, environment)
                    .id(("overlay-actions", id))
                    .on_key_down(walk_actions(vec![
                        keep_focus.clone(),
                        confirm_focus.clone(),
                    ]))
                    .child(confirmation_row(&confirmation, &palette, environment))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(scale.apply(tokens::spacing::RELATED)))
                            .child(
                                Button::new(
                                    ("overlay-keep", id),
                                    confirmation.keep.clone(),
                                    environment,
                                )
                                .on_surface(confirmation_tint(&palette))
                                .track_focus(&keep_focus)
                                .on_activate(move |window, cx| keep(window, cx)),
                            )
                            .child(
                                Button::new(
                                    ("overlay-confirm", id),
                                    confirmation.confirm.clone(),
                                    environment,
                                )
                                .tone(Tone::Warning)
                                .on_surface(confirmation_tint(&palette))
                                .track_focus(&confirm_focus)
                                .on_activate(move |window, cx| confirm(window, cx)),
                            ),
                    )
                    .into_any_element()
            }
            None => {
                let leave = {
                    let close = self.closer(id);
                    live(Rc::new(move |window, cx| close(window, cx)))
                };
                let ask = {
                    let stage = stage.clone();
                    live(Rc::new(move |window, cx| stage.enter(window, cx)))
                };
                let asks = stage.asks && stage.confirmation.is_some();
                let mut present = vec![back_focus.clone()];
                if asks {
                    present.push(ask_focus.clone());
                }
                footer_frame(&palette, environment)
                    .id(("overlay-actions", id))
                    .debug_selector(|| "two-stage-footer".into())
                    .on_key_down(walk_actions(present))
                    .flex_col()
                    .children(refusal.map(|text| {
                        div()
                            .id(("overlay-refusal", id))
                            .role(Role::Alert)
                            .aria_label(text.clone())
                            .child(note(
                                icon::TRIANGLE_ALERT,
                                palette.warning,
                                text.to_string(),
                                "two-stage-refusal",
                                environment,
                            ))
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_end()
                            .gap(px(scale.apply(tokens::spacing::RELATED)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(rgb(palette.text_muted))
                                    .text_size(px(scale.apply(tokens::typography::LABEL.size)))
                                    .child(stage.note.clone()),
                            )
                            .child(
                                Button::new(
                                    ("overlay-back-action", id),
                                    stage.back.clone(),
                                    environment,
                                )
                                .quiet()
                                .on_surface(palette.surface)
                                .track_focus(&back_focus)
                                .on_activate(move |window, cx| leave(window, cx)),
                            )
                            .children(asks.then(|| {
                                Button::new(("overlay-ask", id), stage.ask.clone(), environment)
                                    .on_surface(palette.surface)
                                    .track_focus(&ask_focus)
                                    .on_activate(move |window, cx| ask(window, cx))
                            })),
                    )
                    .into_any_element()
            }
        }
    }

    fn toast_stack(
        &self,
        environment: UiEnvironment,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<impl IntoElement + use<>> {
        let palette = tokens::palette(environment.appearance());
        let scale = environment.preferences().scale;
        let toasts: Vec<_> = self
            .0
            .read(cx)
            .toasts
            .iter()
            .map(|(_, toast, status)| (toast.clone(), status))
            .collect();
        if toasts.is_empty() {
            return None;
        }
        // A toast arrives from just below where it rests and falls back through
        // as it goes, on the same curves and in the same times as a dialog: this
        // is the same motion the shadcn toaster draws, minus the scale the pin
        // has no transform for. See [`TOAST_RISE`].
        //
        // The stack it arrives into and leaves from moves too, and neither
        // direction may be a jump. A toast that has never been measured is taken
        // out of the flow for the one frame it is measured on — it is at zero
        // opacity anyway — so nothing moves while it is measured; from the next
        // frame it is in the flow, and the toasts above it start exactly the
        // distance it turned out to occupy and ride up over that. A leaving one
        // gives its row back the other way, by taking the space above it away as
        // it fades, so the toasts above ride down over the whole exit instead of
        // dropping when it unmounts.
        let gap = scale.apply(tokens::spacing::RELATED);
        let heights = self.0.read(cx).heights.borrow().clone();
        let toasts: Vec<_> = toasts
            .into_iter()
            .map(|(toast, status)| {
                let leaving = status == ToastTransitionStatus::Ending;
                let key = (
                    ElementId::from(SharedString::from(format!("ordo-toast-{}", toast.message))),
                    "progress",
                );
                // A toast with no measurement has never been laid out, which is
                // exactly the frame whose transition has to be seeded: it adopts
                // its first target on the spot, so one that asked for its
                // resting value first would simply be there.
                let measured = heights.get(&toast.message).copied();
                if measured.is_none() {
                    let _: f32 = transition(
                        key.clone(),
                        0.0,
                        Transition::new(Duration::ZERO),
                        window,
                        cx,
                    );
                }
                let progress: f32 = transition(
                    key,
                    if leaving { 0.0 } else { 1.0 },
                    Transition::new(Duration::from_millis(if leaving {
                        tokens::motion::OVERLAY_CLOSE_DURATION_MS.into()
                    } else {
                        tokens::motion::OVERLAY_OPEN_DURATION_MS.into()
                    }))
                    .ease(if leaving {
                        ease_in_cubic
                    } else {
                        ease_out_cubic
                    }),
                    window,
                    cx,
                );
                (toast, leaving, progress, measured)
            })
            .collect();
        // What each toast is holding the ones above it off the bottom edge by,
        // which for a leaving one is only what it has not yet given back.
        let stack_below: Vec<f32> = {
            let mut below = vec![0.0; toasts.len()];
            let mut running = 0.0;
            for (index, (_, leaving, progress, measured)) in toasts.iter().enumerate().rev() {
                below[index] = running;
                if let Some(height) = measured {
                    running += (height + gap) * if *leaving { *progress } else { 1.0 };
                }
            }
            below
        };
        let toasts: Vec<_> = toasts
            .into_iter()
            .enumerate()
            .map(|(index, (toast, leaving, progress, measured))| {
                let key = (
                    ElementId::from(SharedString::from(format!("ordo-toast-{}", toast.message))),
                    "shift",
                );
                let riding = || {
                    Transition::new(Duration::from_millis(
                        tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
                    ))
                    .ease(ease_out_cubic)
                };
                // A stack that grew under this toast moved it a row up between
                // two frames; starting from where it already was and riding up
                // over the arrival is what makes that a movement rather than a
                // jump. A stack that shrank needs none of this: the leaving
                // toast gives its row back continuously, so the layout is
                // already drawing the ride down.
                let below = stack_below[index];
                let previously = self
                    .0
                    .read(cx)
                    .seeded
                    .borrow_mut()
                    .insert(toast.message.clone(), below);
                let mut shift: f32 = transition(key.clone(), 0.0, riding(), window, cx);
                if let Some(gained) = previously
                    .map(|previously| below - previously)
                    .filter(|gained| *gained > 0.0)
                {
                    shift += gained;
                    let _: f32 = transition(
                        key.clone(),
                        shift,
                        Transition::new(Duration::ZERO),
                        window,
                        cx,
                    );
                    shift = transition(key, 0.0, riding(), window, cx);
                }
                (toast, progress, shift, measured, leaving)
            })
            .collect();
        let viewport = window.viewport_size();
        let host = self.clone();
        let order: Vec<SharedString> = toasts
            .iter()
            .map(|(toast, ..)| toast.message.clone())
            .collect();
        let items = toasts
            .into_iter()
            .map(move |(toast, progress, shift, measured, leaving)| {
                let id = toast.message.clone();
                let dismiss = {
                    let host = host.clone();
                    let id = id.clone();
                    move |_: &mut Window, cx: &mut App| host.dismiss_toast(id.clone(), cx)
                };
                div()
                    .id(SharedString::from(format!("ordo-toast-{id}")))
                    .debug_selector({
                        let message = toast.message.clone();
                        move || format!("toast-{message}")
                    })
                    .occlude()
                    .relative()
                    // Out of the flow until it has been measured, so that the
                    // frame it is measured on moves nothing above it. It is at
                    // zero opacity for that frame, so where it sits is
                    // immaterial; it only has to measure the size it will keep.
                    .map(|toast| {
                        let offset = (1.0 - progress) * scale.apply(TOAST_RISE) + shift;
                        match measured {
                            Some(_) => toast.top(px(offset)),
                            None => toast.absolute().bottom(px(-offset)),
                        }
                    })
                    // Leaving, it gives its own row back as it fades: the space
                    // above it is what the stack is packed against, so taking
                    // that away rides everything above it down over the exit
                    // rather than at the end of it.
                    .when_some(measured.filter(|_| leaving), |toast, height| {
                        toast.mt(px(-(height + gap) * (1.0 - progress)))
                    })
                    .opacity(progress)
                    .flex()
                    .items_center()
                    .gap(px(scale.apply(tokens::spacing::RELATED)))
                    .max_w(px((f32::from(viewport.width)
                        - 2.0 * scale.apply(tokens::spacing::SECTION))
                    .max(0.0)))
                    .min_h(px(scale.apply(tokens::density::DEFAULT_CONTROL)))
                    .px(px(scale.apply(tokens::spacing::CONTROL_INSET)))
                    .py(px(scale.apply(tokens::spacing::RELATED)))
                    .rounded(px(scale.apply(tokens::radius::CONTROL)))
                    .bg(rgb(palette.surface))
                    .border_1()
                    .border_color(rgb(palette.border_strong))
                    .shadow(vec![tokens::elevation::floating(
                        environment.appearance(),
                        scale,
                    )])
                    .text_size(px(scale.apply(tokens::typography::LABEL.size)))
                    .child(
                        gpui::svg()
                            .flex_none()
                            .size(px(scale.apply(tokens::icon::CONTROL_SIZE)))
                            .text_color(rgb(match toast.notice {
                                Notice::Confirmation => palette.text_muted,
                                Notice::Failure => palette.warning,
                            }))
                            .data(
                                match toast.notice {
                                    Notice::Confirmation => icon::CHECK,
                                    Notice::Failure => icon::TRIANGLE_ALERT,
                                }
                                .as_bytes(),
                            ),
                    )
                    .child(div().min_w_0().child(toast.message.clone()))
                    .children(toast.undo.clone().map(|(label, activate)| {
                        let dismiss = dismiss.clone();
                        let host = host.clone();
                        let mounted = id.clone();
                        Button::new(
                            SharedString::from(format!("toast-undo-{id}")),
                            label,
                            environment,
                        )
                        .quiet()
                        .on_surface(palette.surface)
                        // Undo on a toast that is already expiring is a picture
                        // of Undo, for the reason a leaving card's actions are.
                        .on_activate(move |window, cx| {
                            if host.leaving(&mounted, cx) {
                                return;
                            }
                            activate(window, cx);
                            dismiss(window, cx);
                        })
                    }))
                    // A persistent failure is dismissed deliberately; a
                    // confirmation leaves on its own and needs no control.
                    .children((toast.notice == Notice::Failure).then(|| {
                        Button::new(
                            SharedString::from(format!("toast-dismiss-{id}")),
                            "Dismiss",
                            environment,
                        )
                        .icon(icon::X)
                        .icon_only()
                        .quiet()
                        .on_surface(palette.surface)
                        .on_activate(move |window, cx| dismiss(window, cx))
                    }))
                    .map(|element| toast_semantics(element, &toast))
            });
        Some(
            deferred(
                gpui::anchored()
                    .position(gpui::point(px(0.0), px(0.0)))
                    .child(
                        // Sized to the viewport, as every anchored layer here
                        // is: an anchored child is placed at its own size, so
                        // `bottom-center` needs a box to be centred in.
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w(viewport.width)
                            .h(viewport.height)
                            .flex()
                            .flex_col()
                            .justify_end()
                            .items_center()
                            .pb(px(scale.apply(tokens::spacing::SECTION)))
                            .gap(px(gap))
                            // The layer sits beside the page, so nothing above a
                            // toast would otherwise take Tab on from its button.
                            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
                            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
                            .on_children_prepainted({
                                let host = self.0.clone();
                                move |bounds, _, cx| {
                                    host.update(cx, |host, _| {
                                        let heights = host.heights.get_mut();
                                        for (message, bounds) in order.iter().zip(bounds) {
                                            heights.insert(
                                                message.clone(),
                                                f32::from(bounds.size.height),
                                            );
                                        }
                                    });
                                }
                            })
                            .children(items),
                    ),
            )
            .with_priority(TOAST_PRIORITY),
        )
    }
}

/// The window, as a box to place a deferred layer in. An anchored child is
/// placed at its own size, so a surface bounded to the viewport needs the
/// viewport to be a box first; `Sheet` builds itself the same one.
fn window_box(window: &Window) -> gpui::Div {
    let viewport = window.viewport_size();
    div()
        .absolute()
        .top_0()
        .left_0()
        .w(viewport.width)
        .h(viewport.height)
}

/// Places a layer at the window's own origin rather than wherever the element
/// that rendered it happens to sit.
fn anchor(child: impl IntoElement) -> gpui::Anchored {
    gpui::anchored()
        .position(gpui::point(px(0.0), px(0.0)))
        .child(child)
}

/// Where a surface's card sits among the deferred layers. Odd, so that the one
/// scrim can sit at the even priority directly beneath the surface it belongs
/// to and still be above the card under that one.
fn card_priority(index: usize) -> usize {
    OVERLAY_PRIORITY + 2 * index + 1
}

fn toast_semantics(
    element: gpui::Stateful<gpui::Div>,
    toast: &Toast,
) -> crate::accessibility::LiveElement {
    let (role, priority) = match toast.notice {
        // Confirmation text is announced once by the host's shared channel.
        Notice::Confirmation => (Role::Status, gpui::accesskit::Live::Off),
        Notice::Failure => (Role::Alert, gpui::accesskit::Live::Assertive),
    };
    crate::accessibility::LiveElement::new(
        element.role(role).aria_label(toast.message.clone()),
        priority,
    )
}

/// The node an operator's assistive technology reads. The base sheet carries no
/// role of its own, so the whole of it — role, name, and description — is
/// Ordo's, which is also what makes it probeable on its own.
fn semantics(overlay: &Overlay, id: usize, holding: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(("overlay-surface", id))
        .debug_selector({
            let title = overlay.title.clone();
            move || format!("overlay-{title}")
        })
        // A card playing its exit is a picture of a surface: it stops taking the
        // pointer the moment it stops being the operator's, so nothing it still
        // covers has to wait out the fade.
        .when(holding, |card| card.occlude())
        .role(Role::Dialog)
        .aria_label(overlay.title.clone())
        .when_some(overlay.description.clone(), |d, text| {
            d.aria_description(text)
        })
}

/// Keeps Tab inside `trap`: step normally, and if that left the trap, keep
/// stepping until it is back inside. This is the half the pin leaves to an
/// application — its own trap element only registers the container.
fn contain(trap: &FocusHandle, backwards: bool, window: &mut Window, cx: &mut App) {
    let before = window.focused(cx);
    let step = |window: &mut Window, cx: &mut App| {
        if backwards {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
    };
    step(window, cx);
    let mut attempts = 0;
    while !trap.contains_focused(window, cx) && attempts < CONTAINMENT_LIMIT {
        step(window, cx);
        attempts += 1;
        if window.focused(cx) == before {
            break;
        }
    }
    // Whatever the walk found, focus ends up inside the surface: giving up on
    // the step that left it outside would be a modal that leaks Tab in exactly
    // the case it exists for.
    if !trap.contains_focused(window, cx) {
        trap.focus(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environment::{ResolvedAppearance, UiPreferences},
        primitives::button::Button,
    };
    use gpui::{Modifiers, Render, TestAppContext};
    use std::cell::Cell;

    struct Harness {
        host: OverlayHost,
        environment: UiEnvironment,
        /// A control the scrim has to keep a press away from.
        beneath: Rc<Cell<usize>>,
        closed: Rc<Cell<usize>>,
        /// How many times the decision the surface asked for was taken.
        taken: Rc<Cell<usize>>,
        focus: FocusHandle,
    }

    impl Harness {
        /// A surface with two focusable controls inside it, which is the least
        /// that can show Tab cycling rather than escaping.
        fn overlay(&self, kind: Surface) -> Overlay {
            let (closed, taken) = (self.closed.clone(), self.taken.clone());
            let overlay = match kind {
                Surface::Dialog => Overlay::dialog("Delete this Mass?"),
                Surface::Slideover => Overlay::slideover("Inspector"),
                Surface::Popover => Overlay::popover(
                    "Pick one",
                    Bounds::new(
                        gpui::point(px(40.0), px(40.0)),
                        gpui::size(px(80.0), px(24.0)),
                    ),
                ),
            };
            overlay
                .description("This cannot be undone.")
                .body(|environment, _, _| {
                    div()
                        .child(Button::new("inside-first", "Rename", environment))
                        .child(Button::new("inside-second", "Duplicate", environment))
                        .into_any_element()
                })
                .primary("Delete", move |_, _| taken.set(taken.get() + 1))
                .on_close(move |_, _| closed.set(closed.get() + 1))
        }
    }

    impl Render for Harness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let environment = self.environment;
            let host = self.host.clone();
            let beneath = self.beneath.clone();
            div()
                .size_full()
                .track_focus(&self.focus)
                .child(Button::new("invoker", "Open", environment).on_activate({
                    let host = host.clone();
                    let overlay = self.overlay(Surface::Dialog);
                    move |window, cx| {
                        host.open(overlay.clone(), window, cx);
                    }
                }))
                .child(
                    // Icon-only, so its tooltip is an observable proxy for the
                    // hover the scrim has to withhold: the same `is_hovered`
                    // gates hover styling and the pointer cursor, neither of
                    // which a test can read back.
                    Button::new("beneath", "Beneath", environment)
                        .icon(icon::ELLIPSIS)
                        .icon_only()
                        .on_activate(move |_, _| beneath.set(beneath.get() + 1)),
                )
                .child(self.host.layer(environment, window, cx))
        }
    }

    fn open(cx: &mut TestAppContext) -> (Entity<Harness>, &mut gpui::VisualTestContext) {
        cx.update(crate::init).unwrap();
        let (view, cx) = cx.add_window_view(|window, cx| {
            let harness = Harness {
                host: OverlayHost::new(cx),
                environment: UiEnvironment::new(
                    UiPreferences::default(),
                    ResolvedAppearance::Light,
                ),
                beneath: Rc::new(Cell::new(0)),
                closed: Rc::new(Cell::new(0)),
                taken: Rc::new(Cell::new(0)),
                focus: cx.focus_handle(),
            };
            window.focus(&harness.focus, cx);
            harness
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (view, cx)
    }

    /// Plays a surface's whole exit, which is what actually unmounts it.
    fn settle(cx: &mut gpui::VisualTestContext) {
        cx.executor().advance_clock(Duration::from_millis(
            tokens::motion::OVERLAY_CLOSE_DURATION_MS.into(),
        ));
        cx.run_until_parked();
    }

    fn press_invoker(cx: &mut gpui::VisualTestContext) {
        let invoker = cx.debug_bounds("button-Open").expect("the invoker renders");
        cx.simulate_click(invoker.center(), Modifiers::default());
        cx.run_until_parked();
    }

    /// Opens a Quit/Cancel dialog, where Quit holds initial focus. Returns the
    /// action handles in visual order (Cancel, Quit).
    fn open_two_action_dialog(
        view: &Entity<Harness>,
        cx: &mut gpui::VisualTestContext,
    ) -> [FocusHandle; 2] {
        let quit = cx.update(|_, cx| cx.focus_handle().tab_stop(true));
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|window, cx| {
            host.open(
                Overlay::dialog("Quit?")
                    .primary("Quit", |_, _| {})
                    .primary_focus(&quit)
                    .secondary("Cancel", |_, _| {}),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let cancel = view.read_with(cx, |view, cx| {
            view.host.0.read(cx).entries.last().unwrap().actions[0].clone()
        });
        [cancel, quit]
    }

    #[gpui::test]
    fn arrow_keys_move_focus_between_a_dialogs_actions_and_wrap(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let [cancel, quit] = open_two_action_dialog(&view, cx);
        cx.update(|window, _| assert!(quit.is_focused(window), "the primary holds focus"));
        for (key, expect_cancel) in [
            ("left", true),
            ("left", false),
            ("right", true),
            ("right", false),
            ("up", true),
            ("down", false),
        ] {
            cx.simulate_keystrokes(key);
            cx.update(|window, _| {
                assert_eq!(cancel.is_focused(window), expect_cancel, "after {key}");
                assert_eq!(quit.is_focused(window), !expect_cancel, "after {key}");
            });
        }
    }

    #[gpui::test]
    fn the_actions_stay_put_when_a_gated_primarys_reason_goes(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let anchor = Bounds::new(
            gpui::point(px(40.0), px(40.0)),
            gpui::size(px(80.0), px(24.0)),
        );
        for surface in [
            Overlay::dialog("Name it"),
            Overlay::slideover("Name it"),
            Overlay::popover("Name it", anchor),
        ] {
            let typed = Rc::new(Cell::new(false));
            let gate = typed.clone();
            cx.update(|window, cx| {
                let overlay = surface
                    .primary_gated(
                        "Go",
                        move |_| {
                            if gate.get() {
                                Availability::Available
                            } else {
                                Availability::unavailable("Type a name first.")
                            }
                        },
                        |_, _| {},
                    )
                    .secondary("Cancel", |_, _| {});
                host.open(overlay, window, cx)
            });
            settle(cx);
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert!(cx.debug_bounds("control-unavailable").is_some());
            let before = ["button-Cancel", "button-Go"].map(|at| cx.debug_bounds(at).unwrap());

            typed.set(true);
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();

            assert!(cx.debug_bounds("control-unavailable").is_none());
            let after = ["button-Cancel", "button-Go"].map(|at| cx.debug_bounds(at).unwrap());
            assert_eq!(before, after);
            cx.simulate_keystrokes("escape");
            settle(cx);
        }
    }

    #[gpui::test]
    fn a_reason_the_leading_action_shares_with_the_primary_is_said_once(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let gate = |_: &App| Availability::unavailable("Type a name first.");
        cx.update(|window, cx| {
            let overlay = Overlay::slideover("Name it")
                .primary_gated("Go", gate, |_, _| {})
                .leading_gated("Later", gate, |_, _| {})
                .secondary("Cancel", |_, _| {});
            host.open(overlay, window, cx)
        });
        settle(cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let later = cx.debug_bounds("button-Later").unwrap();
        let cancel = cx.debug_bounds("button-Cancel").unwrap();
        assert_eq!(
            cancel.top() - later.bottom(),
            px(tokens::spacing::RELATED),
            "no reason of its own sits under the leading action"
        );
    }

    #[gpui::test]
    fn a_surface_that_holds_its_dismissal_stays_until_it_is_closed_by_name(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let asked = Rc::new(Cell::new(0));
        let id = cx.update(|window, cx| {
            let asked = asked.clone();
            host.open(
                Overlay::slideover("Form")
                    .hold_dismissal(move |_, _| {
                        asked.set(asked.get() + 1);
                        true
                    })
                    .secondary("Cancel", |_, _| {}),
                window,
                cx,
            )
        });
        settle(cx);
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!(asked.get(), 1);
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 1);
        cx.update(|window, cx| host.close(id, window, cx));
        settle(cx);
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 0);
        assert_eq!(asked.get(), 1, "closing by name asks nothing");
    }

    #[gpui::test]
    fn a_gated_primary_stays_inert_while_unavailable_and_never_closes_the_surface(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let open_gate = Rc::new(Cell::new(false));
        let taken = Rc::new(Cell::new(0));
        cx.update(|window, cx| {
            let (gate, taken) = (open_gate.clone(), taken.clone());
            host.open(
                Overlay::dialog("Gated")
                    .primary_gated(
                        "Go",
                        move |_| {
                            if gate.get() {
                                Availability::Available
                            } else {
                                Availability::unavailable("Not yet")
                            }
                        },
                        move |_, _| taken.set(taken.get() + 1),
                    )
                    .secondary("Cancel", |_, _| {}),
                window,
                cx,
            )
        });
        settle(cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let go = cx.debug_bounds("button-Go").expect("the primary renders");
        cx.simulate_click(go.center(), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(taken.get(), 0, "an unavailable primary does nothing");
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 1);
        open_gate.set(true);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let go = cx.debug_bounds("button-Go").expect("the primary renders");
        cx.simulate_click(go.center(), Modifiers::default());
        settle(cx);
        assert_eq!(taken.get(), 1);
        assert_eq!(
            cx.update(|_, cx| host.depth(cx)),
            1,
            "an available gated primary does not close"
        );
        // Escape and Cancel still leave a surface whose primary is unavailable.
        open_gate.set(false);
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 0, "Escape closes it");
        cx.update(|window, cx| {
            host.open(
                Overlay::dialog("Gated again")
                    .primary_gated("Go", |_| Availability::unavailable("Not yet"), |_, _| {})
                    .secondary("Cancel", |_, _| {}),
                window,
                cx,
            )
        });
        settle(cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let cancel = cx.debug_bounds("button-Cancel").expect("Cancel renders");
        cx.simulate_click(cancel.center(), Modifiers::default());
        settle(cx);
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 0, "Cancel closes it");
    }

    #[gpui::test]
    fn escape_closes_the_surface_and_gives_focus_back_to_its_invoker(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let invoker = cx
            .debug_bounds("button-Open")
            .expect("the invoker renders")
            .center();
        cx.simulate_click(invoker, Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(view.host.depth(cx), 1);
            assert_eq!(view.host.top(cx).as_deref(), Some("Delete this Mass?"));
        });
        assert!(cx.debug_bounds("overlay-Delete this Mass?").is_some());

        cx.simulate_keystrokes("escape");
        // The exit is played rather than skipped, so the surface is still
        // mounted and already reports itself closed.
        view.read_with(cx, |view, cx| assert_eq!(view.host.depth(cx), 0));
        settle(cx);

        view.read_with(cx, |view, _| assert_eq!(view.closed.get(), 1));
        assert!(cx.debug_bounds("overlay-Delete this Mass?").is_none());
        // The invoker is a button, and the press that opened the surface is
        // where focus has to come back to.
        assert!(cx.debug_bounds("button-Open").is_some());
    }

    /// `DESIGN.md` gives the scrim the first pointer event, and a control the
    /// operator cannot reach must not answer the pointer at all: no activation,
    /// no hover, no cursor of its own.
    #[gpui::test]
    fn the_scrim_dismisses_and_the_control_it_covers_stops_answering(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let beneath = cx
            .debug_bounds("button-Beneath")
            .expect("the covered control renders")
            .center();
        // The control answers the pointer while nothing covers it, or the
        // assertion below would pass for a control that never had a tooltip.
        cx.simulate_mouse_move(beneath, None, Modifiers::default());
        cx.executor()
            .advance_clock(crate::primitives::button::TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();
        assert!(cx.debug_bounds("control-tooltip").is_some());

        press_invoker(cx);
        cx.simulate_mouse_move(beneath, None, Modifiers::default());
        cx.executor()
            .advance_clock(crate::primitives::button::TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("control-tooltip").is_none(),
            "a covered control is not hovered, so it neither names itself nor \
             lends the pointer a cursor"
        );

        cx.simulate_click(beneath, Modifiers::default());
        cx.run_until_parked();
        settle(cx);

        view.read_with(cx, |view, cx| {
            assert_eq!(view.host.depth(cx), 0, "the press dismissed the surface");
            assert_eq!(
                view.beneath.get(),
                0,
                "and nothing underneath it was activated"
            );
        });
    }

    /// Tab is Ordo's to contain: the pin registers a focus trap and leaves the
    /// policy to the styled façade this crate rejects.
    #[gpui::test]
    fn tab_cycles_inside_the_surface_instead_of_escaping_it(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        press_invoker(cx);
        let trap = view.read_with(cx, |view, cx| {
            view.host
                .0
                .read(cx)
                .entries
                .last()
                .expect("one surface is open")
                .focus
                .clone()
        });

        for step in 0..6 {
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(
                    trap.contains_focused(window, cx),
                    "Tab {step} left the modal surface"
                );
            });
        }
        for step in 0..6 {
            cx.simulate_keystrokes("shift-tab");
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(
                    trap.contains_focused(window, cx),
                    "Shift+Tab {step} left the modal surface"
                );
            });
        }
    }

    #[gpui::test]
    fn a_nested_slideover_keeps_its_parent_and_returns_focus_to_it(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        press_invoker(cx);
        let (parent, child) = view.read_with(cx, |view, _| {
            (
                view.overlay(Surface::Slideover),
                Overlay::slideover("Song details").body(|_, _, _| div().into_any_element()),
            )
        });
        cx.update(|window, cx| view.read(cx).host.clone().open(parent, window, cx));
        cx.run_until_parked();
        let outer = view.read_with(cx, |view, cx| {
            view.host.0.read(cx).entries.last().unwrap().focus.clone()
        });

        cx.update(|window, cx| view.read(cx).host.clone().open(child, window, cx));
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(view.host.depth(cx), 3, "the parents are kept, not replaced");
            assert_eq!(view.host.top(cx).as_deref(), Some("Song details"));
        });
        assert!(cx.debug_bounds("overlay-Inspector").is_some());
        // `DESIGN.md` gives every overlay and its scrim one layer, and says
        // surfaces do not grow more dramatic with nesting. The dim belongs to
        // the layer, so three surfaces are behind one of it rather than three.
        assert!(cx.debug_bounds("overlay-scrim").is_some());

        let child_focus = cx.update(|window, cx| window.focused(cx).unwrap());
        cx.simulate_keystrokes("f6 shift-f6");
        cx.update(|window, _| assert!(child_focus.is_focused(window)));

        cx.simulate_keystrokes("escape");
        settle(cx);
        view.read_with(cx, |view, cx| {
            assert_eq!(view.host.depth(cx), 2);
            assert_eq!(view.host.top(cx).as_deref(), Some("Inspector"));
        });
        cx.update(|window, cx| {
            assert!(
                outer.contains_focused(window, cx),
                "closing the child returns focus to the parent that opened it"
            );
        });
    }

    /// A slideover advances from the right rather than appearing at rest, which
    /// is the half of `DESIGN.md`'s enter timing a test can see. It is also what
    /// the seeded first frame buys: a transition handed its resting value first
    /// would simply adopt it.
    #[gpui::test]
    fn a_slideover_advances_from_the_right_and_comes_to_rest(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let slideover = view.read_with(cx, |view, _| view.overlay(Surface::Slideover));
        cx.update(|window, cx| view.read(cx).host.clone().open(slideover, window, cx));
        // Drawn without letting the clock run, so this is the surface's first
        // frame rather than some way into its entry.
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let entering = cx.debug_bounds("overlay-Inspector").expect("it is mounted");
        let viewport = cx.update(|window, _| window.viewport_size());
        assert!(
            entering.origin.x >= viewport.width,
            "it starts outside the viewport it advances into"
        );

        // The animation frame the transition asks for is the platform's, and
        // the test platform has none, so the frame is asked for by hand.
        cx.executor().advance_clock(Duration::from_millis(
            tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let resting = cx.debug_bounds("overlay-Inspector").unwrap();
        assert!(
            resting.right() <= viewport.width
                && viewport.width - resting.right()
                    <= px(tokens::density::WORKSPACE_GUTTER_WIDE + 1.0),
            "and comes to rest one exterior gutter from the edge"
        );
    }

    /// A side pane comes in from its own edge, and its scrim blocks without
    /// dimming. A dialog over it brings the dim back.
    #[gpui::test]
    fn a_side_pane_rests_at_its_own_edge_and_dims_nothing(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let pane = Overlay::side_pane("Outline", Edge::Left);
        cx.update(|window, cx| host.open(pane, window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let entering = cx.debug_bounds("overlay-Outline").expect("it is mounted");
        assert!(entering.right() <= px(0.0), "it starts outside the window");
        cx.executor().advance_clock(Duration::from_millis(
            tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let resting = cx.debug_bounds("overlay-Outline").expect("it stays");
        assert!(
            resting.left() >= px(0.0)
                && resting.left() <= px(tokens::density::WORKSPACE_GUTTER_WIDE + 1.0),
            "it rests one gutter from the left edge: {resting:?}"
        );
        assert!(cx.debug_bounds("overlay-scrim").is_some());
        assert!(!cx.update(|_, cx| host.dims(cx)));

        let dialog = view.read_with(cx, |view, _| view.overlay(Surface::Dialog));
        cx.update(|window, cx| host.open(dialog, window, cx));
        assert!(cx.update(|_, cx| host.dims(cx)));
    }

    /// Decision 299: a slideover closes from a ✕ at the start of its header,
    /// named for the panel; a dialog keeps its ✕ at the trailing end.
    #[gpui::test]
    fn a_slideover_leads_its_header_with_close_and_a_dialog_trails_it(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let slideover = view.read_with(cx, |view, _| view.overlay(Surface::Slideover));
        cx.update(|window, cx| view.read(cx).host.clone().open(slideover, window, cx));
        cx.executor().advance_clock(Duration::from_millis(
            tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let surface = cx.debug_bounds("overlay-Inspector").unwrap();
        let close = cx.debug_bounds("button-Close").unwrap();
        assert!(
            close.center().x < surface.center().x,
            "a slideover's close leads its header"
        );
        cx.simulate_mouse_move(close.center(), None, gpui::Modifiers::default());
        cx.executor()
            .advance_clock(crate::primitives::button::TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();
        assert!(cx.debug_bounds("control-tooltip").is_some());

        let (_, cx) = open(cx);
        press_invoker(cx);
        let dialog = cx.debug_bounds("overlay-Delete this Mass?").unwrap();
        let close = cx.debug_bounds("button-Close").unwrap();
        assert!(
            close.center().x > dialog.center().x,
            "a dialog's close stays at the trailing end"
        );
    }

    /// A dialog rises into its fade and falls back through it, because the pin
    /// has no transform to grow one with. See [`DIALOG_RISE`].
    #[gpui::test]
    fn a_dialog_rises_into_its_fade_and_falls_back_out_of_it(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        press_invoker(cx);
        let entering = cx
            .debug_bounds("overlay-Delete this Mass?")
            .expect("it is mounted");

        cx.executor().advance_clock(Duration::from_millis(
            tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let resting = cx.debug_bounds("overlay-Delete this Mass?").unwrap();
        assert_eq!(
            entering.origin.y - resting.origin.y,
            px(DIALOG_RISE),
            "it starts one spacing step low and rises exactly that far"
        );
        assert_eq!(
            entering.size, resting.size,
            "the rise is a correction after layout, so nothing reflows with it"
        );

        cx.simulate_keystrokes("escape");
        cx.executor().advance_clock(Duration::from_millis(
            (tokens::motion::OVERLAY_CLOSE_DURATION_MS / 2).into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let leaving = cx.debug_bounds("overlay-Delete this Mass?").unwrap();
        assert!(
            leaving.origin.y > resting.origin.y,
            "and falls back through on the way out"
        );
        settle(cx);
        view.read_with(cx, |view, cx| assert_eq!(view.host.depth(cx), 0));
    }

    /// The card is still on screen for the length of its exit, and opacity gates
    /// neither the hit test nor a listener — so the decision it was asking for
    /// has to be taken once however many times it is pressed. On this surface
    /// twice is a second delete.
    #[gpui::test]
    fn a_decision_is_taken_once_however_long_the_card_stays_on_screen(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        press_invoker(cx);
        let primary = cx
            .debug_bounds("button-Delete")
            .expect("the primary action renders")
            .center();

        cx.simulate_click(primary, Modifiers::default());
        cx.executor().advance_clock(Duration::from_millis(
            (tokens::motion::OVERLAY_CLOSE_DURATION_MS / 2).into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(
            cx.debug_bounds("button-Delete")
                .map(|button| button.center()),
            Some(primary),
            "the card is still where it was, which is what makes the rest of this a test"
        );

        cx.simulate_click(primary, Modifiers::default());
        cx.run_until_parked();
        settle(cx);
        view.read_with(cx, |view, _| {
            assert_eq!(view.taken.get(), 1, "the delete ran once, not twice");
            assert_eq!(view.closed.get(), 1, "and the surface closed once");
        });
    }

    /// Undo on a toast that is already expiring is the same picture of a
    /// control, and an undo applied twice is the same damage.
    #[gpui::test]
    fn undo_is_applied_once_however_long_the_toast_stays_on_screen(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let undone = Rc::new(Cell::new(0));
        cx.update({
            let undone = undone.clone();
            |_, cx| {
                host.notify(
                    Toast::confirmation("Cue removed.")
                        .undo("Undo", move |_, _| undone.set(undone.get() + 1)),
                    cx,
                );
            }
        });
        mounted(cx);
        let undo = cx
            .debug_bounds("button-Undo")
            .expect("a confirmation carries its Undo")
            .center();

        cx.simulate_click(undo, Modifiers::default());
        cx.executor().advance_clock(Duration::from_millis(
            (tokens::motion::OVERLAY_CLOSE_DURATION_MS / 2).into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.simulate_click(undo, Modifiers::default());
        cx.run_until_parked();
        settle(cx);

        assert_eq!(undone.get(), 1, "the undo applied once, not twice");
        view.read_with(cx, |view, cx| assert!(view.host.toasts(cx).is_empty()));
    }

    /// `DESIGN.md` will not let motion delay the next input, and an exit is
    /// motion: a surface stops being the operator's when it starts leaving, not
    /// when it finishes leaving.
    #[gpui::test]
    fn a_surface_gives_the_window_back_the_moment_it_starts_leaving(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let beneath = cx
            .debug_bounds("button-Beneath")
            .expect("the covered control renders")
            .center();
        press_invoker(cx);
        let invoker = view.read_with(cx, |view, cx| {
            view.host.0.read(cx).entries[0]
                .invoker
                .clone()
                .expect("the press that opened it had focus")
        });

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("overlay-Delete this Mass?").is_some(),
            "the exit is still playing, which is what makes the rest of this a test"
        );
        cx.update(|window, cx| {
            assert!(
                invoker.contains_focused(window, cx),
                "focus is already back with whatever opened it"
            );
        });

        cx.simulate_mouse_move(beneath, None, Modifiers::default());
        cx.executor()
            .advance_clock(crate::primitives::button::TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("control-tooltip").is_some(),
            "a control the leaving surface covered answers the pointer again"
        );
        cx.simulate_click(beneath, Modifiers::default());
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(
                view.beneath.get(),
                1,
                "and the press reaches it rather than dying in the exit"
            );
        });
        settle(cx);
        view.read_with(cx, |view, cx| assert_eq!(view.host.depth(cx), 0));
    }

    /// Motion may never delay the next input: a surface still playing its exit
    /// does not hold up the one that replaces it, and its pending removal takes
    /// only itself.
    #[gpui::test]
    fn a_surface_opened_during_an_exit_survives_that_exit(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        press_invoker(cx);
        cx.simulate_keystrokes("escape");

        let replacement = Overlay::slideover("Inspector");
        cx.update(|window, cx| view.read(cx).host.clone().open(replacement, window, cx));
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(view.host.top(cx).as_deref(), Some("Inspector"));
        });

        settle(cx);
        view.read_with(cx, |view, cx| {
            assert_eq!(view.host.depth(cx), 1, "only the closing surface left");
            assert_eq!(view.host.top(cx).as_deref(), Some("Inspector"));
        });
        assert!(cx.debug_bounds("overlay-Delete this Mass?").is_none());
        assert!(cx.debug_bounds("overlay-Inspector").is_some());
    }

    /// Reduced motion removes the movement, and with it the wait: the exit is
    /// not merely shortened, there is nothing left to play.
    #[gpui::test]
    fn reduced_motion_removes_the_movement_and_the_wait(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        press_invoker(cx);
        let entered = cx
            .debug_bounds("overlay-Delete this Mass?")
            .expect("the surface is at its resting place on the first frame");

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(
                view.host.depth(cx),
                0,
                "no exit is played, so nothing waits on one"
            );
        });
        assert!(cx.debug_bounds("overlay-Delete this Mass?").is_none());
        assert!(entered.size.width > px(0.0));
    }

    #[gpui::test]
    fn a_confirmation_expires_and_an_owned_failure_waits_to_be_dismissed(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        cx.update(|_, cx| {
            let host = view.read(cx).host.clone();
            host.notify(
                Toast::confirmation("Cue removed.").undo("Undo", |_, _| {}),
                cx,
            );
            host.notify(Toast::failure("Congregation display disconnected."), cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(view.host.toasts(cx).len(), 2);
        });
        assert!(cx.debug_bounds("toast-Cue removed.").is_some());
        assert!(cx.debug_bounds("button-Undo").is_some());
        // `DESIGN.md` asks for one deduplicated status channel, so the same
        // operational change reported again replaces its own toast.
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|_, cx| {
            host.notify(
                Toast::confirmation("Cue removed.").undo("Undo", |_, _| {}),
                cx,
            )
        });
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(view.host.toasts(cx).len(), 2, "the repeat replaced itself");
        });

        cx.executor()
            .advance_clock(TOAST_TIMEOUT + Duration::from_secs(1));
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(
                view.host.toasts(cx),
                vec![SharedString::from("Congregation display disconnected.")],
                "the confirmation expired and the owned failure did not"
            );
        });

        cx.update(|_, cx| host.dismiss_toast("Congregation display disconnected.", cx));
        cx.run_until_parked();
        view.read_with(cx, |view, cx| {
            assert_eq!(
                view.host.toasts(cx).len(),
                1,
                "a dismissed toast is still on screen for the length of its exit"
            );
        });
        settle(cx);
        view.read_with(cx, |view, cx| assert!(view.host.toasts(cx).is_empty()));
    }

    #[gpui::test]
    fn a_confirmation_still_leaves_when_its_timer_fires_before_its_time(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|_, cx| {
            host.0
                .update(cx, |host, _| host.early = Duration::from_millis(1));
            host.notify(Toast::confirmation("Cue removed."), cx);
        });
        cx.run_until_parked();
        for _ in 0..4 {
            cx.executor()
                .advance_clock(TOAST_TIMEOUT + Duration::from_secs(1));
            cx.run_until_parked();
        }
        cx.update(|_, cx| assert!(host.toasts(cx).is_empty()));
    }

    #[gpui::test]
    fn an_expired_confirmation_can_announce_the_same_message_again(cx: &mut TestAppContext) {
        use gpui::Element;
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let label = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                let element = host.0.read(cx).status.render().into_element();
                let mut node = gpui::accesskit::Node::new(element.a11y_role().unwrap());
                element.write_a11y_info(&mut node);
                node.label().map(str::to_owned)
            })
        };
        cx.update(|_, cx| {
            host.notify(Toast::confirmation("Saved"), cx);
            host.notify(Toast::confirmation("Saved"), cx);
        });
        assert_eq!(label(cx).as_deref(), Some("Saved"));
        cx.update(|_, cx| assert_eq!(host.toasts(cx).len(), 1));
        cx.executor()
            .advance_clock(TOAST_TIMEOUT + Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(
            label(cx),
            None,
            "expiry resets the announcement, not only the visible toast"
        );
        cx.update(|_, cx| host.notify(Toast::confirmation("Saved"), cx));
        assert_eq!(label(cx).as_deref(), Some("Saved"));
        cx.update(|_, cx| host.announce_status("Inspector shown", cx));
        cx.executor()
            .advance_clock(TOAST_TIMEOUT + Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(
            label(cx).as_deref(),
            Some("Inspector shown"),
            "an old toast cannot clear a different current transition"
        );
    }

    /// A toast is out of the flow for the frame it is measured on, so the
    /// stack's own geometry is what the frame after that draws.
    fn mounted(cx: &mut gpui::VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    /// A toast arrives from below and leaves the same way, rather than cutting
    /// in and out. See [`TOAST_RISE`].
    #[gpui::test]
    fn a_toast_arrives_from_below_and_falls_back_out(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|_, cx| host.notify(Toast::failure("Congregation display lost."), cx));
        mounted(cx);
        let arriving = cx
            .debug_bounds("toast-Congregation display lost.")
            .expect("it is mounted");

        cx.executor().advance_clock(Duration::from_millis(
            tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let resting = cx.debug_bounds("toast-Congregation display lost.").unwrap();
        assert_eq!(
            arriving.origin.y - resting.origin.y,
            px(TOAST_RISE),
            "it arrives one control height below where it rests"
        );

        cx.update(|_, cx| host.dismiss_toast("Congregation display lost.", cx));
        cx.executor().advance_clock(Duration::from_millis(
            (tokens::motion::OVERLAY_CLOSE_DURATION_MS / 2).into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("toast-Congregation display lost.")
                .unwrap()
                .origin
                .y
                > resting.origin.y,
            "and falls back through on the way out rather than vanishing"
        );
    }

    /// The toast a newcomer pushes up rides up rather than being redrawn a row
    /// higher, which is the only movement in the stack the layout would
    /// otherwise draw as a cut.
    #[gpui::test]
    fn an_earlier_toast_rides_up_for_the_one_that_arrives_under_it(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|_, cx| host.notify(Toast::failure("Congregation display lost."), cx));
        mounted(cx);
        cx.executor().advance_clock(Duration::from_millis(
            tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let alone = cx.debug_bounds("toast-Congregation display lost.").unwrap();

        cx.update(|_, cx| host.notify(Toast::confirmation("Cue removed."), cx));
        cx.run_until_parked();
        assert_eq!(
            cx.debug_bounds("toast-Congregation display lost.")
                .unwrap()
                .origin,
            alone.origin,
            "the frame the newcomer is measured on leaves the stack alone"
        );
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(
            cx.debug_bounds("toast-Congregation display lost.")
                .unwrap()
                .origin,
            alone.origin,
            "and the frame it joins the stack on starts where the earlier toast \
             already was, rather than a row above it"
        );

        cx.executor().advance_clock(Duration::from_millis(
            tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("toast-Congregation display lost.")
                .unwrap()
                .origin
                .y
                < alone.origin.y,
            "it rides up over the arrival and comes to rest a row higher"
        );
    }

    /// And the toast a leaving one was holding up rides back down over that
    /// exit, rather than dropping the moment it unmounts.
    #[gpui::test]
    fn a_toast_rides_back_down_as_the_one_under_it_leaves(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let rest = |cx: &mut gpui::VisualTestContext| {
            cx.executor().advance_clock(Duration::from_millis(
                tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
            ));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        };
        cx.update(|_, cx| host.notify(Toast::failure("Congregation display lost."), cx));
        mounted(cx);
        rest(cx);
        let alone = cx.debug_bounds("toast-Congregation display lost.").unwrap();

        cx.update(|_, cx| host.notify(Toast::confirmation("Cue removed."), cx));
        mounted(cx);
        rest(cx);
        let stacked = cx.debug_bounds("toast-Congregation display lost.").unwrap();
        assert!(stacked.origin.y < alone.origin.y, "it was pushed up");

        cx.update(|_, cx| host.dismiss_toast("Cue removed.", cx));
        cx.executor().advance_clock(Duration::from_millis(
            (tokens::motion::OVERLAY_CLOSE_DURATION_MS / 2).into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let riding = cx.debug_bounds("toast-Congregation display lost.").unwrap();
        assert!(
            riding.origin.y > stacked.origin.y && riding.origin.y < alone.origin.y,
            "it is on its way back down while the one under it is still leaving"
        );

        settle(cx);
        assert!(cx.debug_bounds("toast-Cue removed.").is_none());
        assert_eq!(
            cx.debug_bounds("toast-Congregation display lost.")
                .unwrap()
                .origin,
            alone.origin,
            "and arrives where it started, without a drop at the end"
        );
    }

    /// The final node the operator's assistive technology reads, captured from
    /// the element because the test platform activates no tree; see
    /// `docs/qualification/GPUI-BASE-T0.3.md`.
    #[gpui::test]
    fn the_surface_names_and_describes_itself_as_a_dialog(cx: &mut TestAppContext) {
        use gpui::{Element, accesskit};
        let (view, cx) = open(cx);
        let overlay = view.read_with(cx, |view, _| view.overlay(Surface::Slideover));
        let element = semantics(&overlay, 0, true);
        let mut node = accesskit::Node::new(element.a11y_role().expect("a semantic element"));
        element.write_a11y_info(&mut node);

        assert_eq!(node.role(), accesskit::Role::Dialog);
        assert_eq!(node.label(), Some("Inspector"));
        assert_eq!(
            node.description(),
            Some("This cannot be undone."),
            "complete text is a description, never part of the name"
        );
    }

    #[gpui::test]
    fn toast_nodes_use_one_polite_channel_and_explicit_urgent_failures(cx: &mut TestAppContext) {
        use gpui::{
            Element,
            accesskit::{Live, Node},
        };
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        for (toast, role, priority) in [
            (Toast::confirmation("Saved"), Role::Status, Live::Off),
            (
                Toast::failure("Export failed"),
                Role::Alert,
                Live::Assertive,
            ),
        ] {
            let element = toast_semantics(div().id("toast"), &toast);
            let mut node = Node::new(element.a11y_role().unwrap());
            element.write_a11y_info(&mut node);
            assert_eq!(node.role(), role);
            assert_eq!(node.live(), Some(priority));
            assert_eq!(node.label(), Some(toast.message.as_ref()));
            cx.update(|_, cx| host.notify(toast.clone(), cx));
            cx.update(|_, cx| host.notify(toast.clone(), cx));
        }
        cx.update(|_, cx| {
            assert_eq!(host.toasts(cx).len(), 2);
            let element = host.0.read(cx).status.render().into_element();
            let mut node = Node::new(element.a11y_role().unwrap());
            element.write_a11y_info(&mut node);
            assert_eq!(node.label(), Some("Saved"));
            assert_eq!(node.live(), Some(Live::Polite));
        });
    }

    /// Overlays must sit under a popup opened from inside one, and both must
    /// sit under a tooltip. Base states the same relation for its own layers.
    #[test]
    fn the_layer_order_puts_a_popup_above_every_overlay() {
        const {
            assert!(OVERLAY_PRIORITY < TOAST_PRIORITY);
            assert!(TOAST_PRIORITY < gpui_base::POPUP_PRIORITY);
        }
    }

    /// A slideover with a gated leading action, the decision pair, and the
    /// number of times the leading action ran.
    fn open_with_leading(
        view: &Entity<Harness>,
        cx: &mut gpui::VisualTestContext,
        available: Rc<Cell<bool>>,
        ran: Rc<Cell<usize>>,
    ) -> OverlayHost {
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|window, cx| {
            host.open(
                Overlay::slideover("Details")
                    .primary_gated("Save", |_| Availability::Available, |_, _| {})
                    .secondary("Cancel", |_, _| {})
                    .leading_gated(
                        "Copy",
                        move |_| {
                            if available.get() {
                                Availability::Available
                            } else {
                                Availability::unavailable("Not yet")
                            }
                        },
                        move |_, _| ran.set(ran.get() + 1),
                    ),
                window,
                cx,
            )
        });
        settle(cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        host
    }

    #[gpui::test]
    fn a_leading_action_is_inert_while_unavailable_and_never_closes_the_surface(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = open(cx);
        let (available, ran) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
        let host = open_with_leading(&view, cx, available.clone(), ran.clone());
        let copy = cx
            .debug_bounds("button-Copy")
            .expect("the leading action renders");
        cx.simulate_click(copy.center(), Modifiers::default());
        settle(cx);
        assert_eq!(ran.get(), 0, "an unavailable leading action does nothing");
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 1);
        available.set(true);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let copy = cx
            .debug_bounds("button-Copy")
            .expect("the leading action renders");
        cx.simulate_click(copy.center(), Modifiers::default());
        settle(cx);
        assert_eq!(ran.get(), 1);
        assert_eq!(
            cx.update(|_, cx| host.depth(cx)),
            1,
            "taking the leading action leaves the close to its caller"
        );
    }

    #[gpui::test]
    fn the_arrow_keys_walk_the_leading_action_then_the_decision_pair(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = open_with_leading(&view, cx, Rc::new(Cell::new(true)), Rc::new(Cell::new(0)));
        let [cancel, save, copy] = view.read_with(cx, |view, cx| {
            let entries = &view.host.0.read(cx).entries;
            let actions = &entries.last().unwrap().actions;
            [actions[0].clone(), actions[1].clone(), actions[2].clone()]
        });
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 1);
        cx.update(|window, cx| copy.focus(window, cx));
        // Visual order is Copy, Cancel, Save, and the walk wraps.
        for (key, expect) in [
            ("right", &cancel),
            ("right", &save),
            ("right", &copy),
            ("left", &save),
            ("left", &cancel),
            ("left", &copy),
        ] {
            cx.simulate_keystrokes(key);
            cx.update(|window, _| assert!(expect.is_focused(window), "after {key}"));
        }
    }

    #[gpui::test]
    fn escape_first_keeps_the_surface_only_while_its_handler_claims_the_key(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let claim = Rc::new(Cell::new(true));
        let inside = cx.update(|_, cx| cx.focus_handle().tab_stop(true));
        let body_claim = claim.clone();
        let body_focus = inside.clone();
        cx.update(|window, cx| {
            host.open(
                Overlay::slideover("Picker").body(move |_, _, _| {
                    let claim = body_claim.clone();
                    escape_first(div().track_focus(&body_focus), move |_, _| {
                        let claimed = claim.get();
                        claim.set(false);
                        claimed
                    })
                    .child("inside")
                    .into_any_element()
                }),
                window,
                cx,
            )
        });
        settle(cx);
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            inside.focus(window, cx);
        });
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!(
            cx.update(|_, cx| host.depth(cx)),
            1,
            "the handler claimed Escape"
        );
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            inside.focus(window, cx);
        });
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!(
            cx.update(|_, cx| host.depth(cx)),
            0,
            "declined, so it closes"
        );
    }

    fn open_popover(
        view: &Entity<Harness>,
        anchor: Bounds<Pixels>,
        cx: &mut gpui::VisualTestContext,
    ) {
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|window, cx| {
            host.open(
                Overlay::popover("Pick one", anchor).body(|environment, _, _| {
                    div()
                        .child(Button::new("pop-first", "First", environment))
                        .child(Button::new("pop-second", "Second", environment))
                        .into_any_element()
                }),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn anchor_at(x: f32, y: f32) -> Bounds<Pixels> {
        Bounds::new(gpui::point(px(x), px(y)), gpui::size(px(80.0), px(24.0)))
    }

    fn card(cx: &mut gpui::VisualTestContext) -> Bounds<Pixels> {
        cx.debug_bounds("overlay-Pick one")
            .expect("the popover renders")
    }

    #[gpui::test]
    fn a_popover_opens_against_its_anchor_without_dimming_the_window(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let anchor = anchor_at(120.0, 60.0);
        open_popover(&view, anchor, cx);

        let card = card(cx);
        assert!(
            (f32::from(card.left()) - 120.0).abs() < 1.0,
            "left edges line up: {card:?}"
        );
        assert!(
            card.top() >= anchor.bottom() && f32::from(card.top() - anchor.bottom()) < 24.0,
            "it sits just under the anchor: {card:?}"
        );
        assert!(
            cx.debug_bounds("overlay-scrim").is_none(),
            "a popover does not dim the window"
        );
    }

    #[gpui::test]
    fn a_roomy_popover_is_wider(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|window, cx| {
            let anchor = anchor_at(120.0, 60.0);
            host.open(Overlay::popover("Pick one", anchor).roomy(), window, cx)
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        assert_eq!(f32::from(card(cx).size.width), POPOVER_ROOMY_WIDTH);
    }

    #[gpui::test]
    fn a_popover_is_never_taller_than_the_window(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        cx.simulate_resize(gpui::size(px(800.0), px(300.0)));
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|window, cx| {
            // Far below the window, as a row scrolled out of sight is.
            let overlay = Overlay::popover("Pick one", anchor_at(120.0, 900.0))
                .roomy()
                .body(|_, _, _| div().h(px(600.0)).into_any_element());
            host.open(overlay, window, cx)
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let card = card(cx);
        assert!(
            card.top() >= px(0.0) && card.bottom() <= px(300.0),
            "{card:?}"
        );
    }

    #[gpui::test]
    fn a_popover_flips_above_when_there_is_no_room_below(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let viewport = cx.update(|window, _| window.viewport_size());
        let anchor = anchor_at(120.0, f32::from(viewport.height) - 40.0);
        open_popover(&view, anchor, cx);

        let card = card(cx);
        assert!(
            card.bottom() <= anchor.top(),
            "it sits above the anchor, not over it: {card:?} vs {anchor:?}"
        );
        assert!(card.top() >= px(0.0), "and stays on screen: {card:?}");
    }

    #[gpui::test]
    fn a_popover_stays_inside_the_viewport_at_the_right_edge(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let viewport = cx.update(|window, _| window.viewport_size());
        open_popover(&view, anchor_at(f32::from(viewport.width) - 40.0, 60.0), cx);

        let card = card(cx);
        assert!(card.right() <= viewport.width, "{card:?} in {viewport:?}");
        assert!(card.left() >= px(0.0));
    }

    #[gpui::test]
    fn escape_closes_a_popover_and_gives_focus_back_to_its_invoker(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        open_popover(&view, anchor_at(120.0, 60.0), cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 1);

        cx.simulate_keystrokes("escape");
        settle(cx);

        assert_eq!(cx.update(|_, cx| host.depth(cx)), 0);
        let focus = view.read_with(cx, |view, _| view.focus.clone());
        assert!(
            cx.update(|window, _| focus.is_focused(window)),
            "focus is back where it was when the popover opened"
        );
    }

    #[gpui::test]
    fn a_press_outside_a_popover_closes_it_and_reaches_nothing_beneath(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        open_popover(&view, anchor_at(120.0, 60.0), cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let beneath = cx
            .debug_bounds("button-Beneath")
            .expect("the control beneath renders")
            .center();

        cx.simulate_click(beneath, Modifiers::default());
        settle(cx);

        assert_eq!(cx.update(|_, cx| host.depth(cx)), 0);
        assert_eq!(view.read_with(cx, |view, _| view.beneath.get()), 0);
    }

    #[gpui::test]
    fn tab_stays_inside_a_popover(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        open_popover(&view, anchor_at(120.0, 60.0), cx);
        let trap = view.read_with(cx, |view, cx| {
            view.host
                .0
                .read(cx)
                .entries
                .last()
                .expect("open")
                .focus
                .clone()
        });

        for step in 0..6 {
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(
                    trap.contains_focused(window, cx),
                    "Tab {step} left the popover"
                );
            });
        }
    }

    /// A tall body, so the footer is only reachable if it does not scroll.
    fn tall_body(_: UiEnvironment, _: &mut Window, _: &mut App) -> AnyElement {
        div()
            .h(px(3000.0))
            .child("A long comparison")
            .into_any_element()
    }

    /// Lets a surface finish entering, so its controls are where a click lands.
    fn rest(cx: &mut gpui::VisualTestContext) {
        cx.executor().advance_clock(Duration::from_millis(
            tokens::motion::OVERLAY_OPEN_DURATION_MS.into(),
        ));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn click(cx: &mut gpui::VisualTestContext, selector: &'static str) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} renders"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// A comparison-shaped surface: wide, Back-led, with the two-stage footer.
    fn open_two_stage(
        view: &Entity<Harness>,
        cx: &mut gpui::VisualTestContext,
        confirmed: Rc<Cell<usize>>,
        asks: bool,
    ) -> TwoStage {
        let stage = cx.update(|_, cx| {
            let stage = TwoStage::new("Read-only comparison", "Back", "Restore this revision", cx)
                .confirmation(
                    "Restore the whole Arrangement?",
                    "It becomes a new revision.",
                    "Keep current",
                    "Restore entire Arrangement",
                    move |_, _| confirmed.set(confirmed.get() + 1),
                );
            if asks { stage } else { stage.without_ask() }
        });
        let host = view.read_with(cx, |view, _| view.host.clone());
        let on_stage = stage.clone();
        cx.update(|window, cx| {
            host.open(
                Overlay::slideover("Compare revision")
                    .back("Back to History")
                    .wide()
                    .body(tall_body)
                    .two_stage(on_stage),
                window,
                cx,
            )
        });
        rest(cx);
        stage
    }

    #[gpui::test]
    fn two_stage_ask_turns_the_footer_into_the_confirmation_and_focuses_keep(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = open(cx);
        let confirmed = Rc::new(Cell::new(0));
        let stage = open_two_stage(&view, cx, confirmed.clone(), true);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let depth = cx.update(|_, cx| host.depth(cx));
        assert!(cx.debug_bounds("button-Back").is_some());
        assert!(cx.debug_bounds("button-Restore this revision").is_some());
        assert!(cx.debug_bounds("two-stage-message").is_none());
        assert!(!cx.update(|_, cx| stage.is_confirming(cx)));

        click(cx, "button-Restore this revision");
        assert!(cx.update(|_, cx| stage.is_confirming(cx)));
        assert!(cx.debug_bounds("two-stage-message").is_some(), "in place");
        assert!(cx.debug_bounds("button-Keep current").is_some());
        assert!(
            cx.debug_bounds("button-Restore entire Arrangement")
                .is_some()
        );
        assert!(
            cx.debug_bounds("button-Restore this revision").is_none(),
            "the initial footer is replaced, not stacked"
        );
        assert!(cx.debug_bounds("button-Back").is_none());
        cx.update(|window, _| {
            assert!(stage.handles[2].is_focused(window), "focus is on Keep");
        });
        assert_eq!(confirmed.get(), 0, "asking decides nothing");

        click(cx, "button-Restore entire Arrangement");
        assert_eq!(confirmed.get(), 1, "Confirm takes the decision once");
        assert_eq!(
            cx.update(|_, cx| host.depth(cx)),
            depth,
            "Confirm leaves the surface to its caller"
        );
    }

    #[gpui::test]
    fn two_stage_keep_and_escape_return_the_initial_footer(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let stage = open_two_stage(&view, cx, Rc::new(Cell::new(0)), true);
        let depth = cx.update(|_, cx| host.depth(cx));

        click(cx, "button-Restore this revision");
        click(cx, "button-Keep current");
        assert!(!cx.update(|_, cx| stage.is_confirming(cx)));
        assert!(cx.debug_bounds("button-Restore this revision").is_some());
        cx.update(|window, _| {
            assert!(stage.handles[1].is_focused(window), "focus is back on Ask");
        });

        click(cx, "button-Restore this revision");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(!cx.update(|_, cx| stage.is_confirming(cx)));
        assert!(cx.debug_bounds("button-Restore this revision").is_some());
        cx.update(|window, _| assert!(stage.handles[1].is_focused(window)));
        assert_eq!(
            cx.update(|_, cx| host.depth(cx)),
            depth,
            "Escape in the confirmation does not close the surface"
        );

        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!(
            cx.update(|_, cx| host.depth(cx)),
            depth - 1,
            "Escape in the initial footer closes as usual"
        );
    }

    #[gpui::test]
    fn two_stage_refusal_shows_in_the_footer_and_returns_a_usable_state(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let stage = open_two_stage(&view, cx, Rc::new(Cell::new(0)), true);
        click(cx, "button-Restore this revision");
        cx.update(|_, cx| stage.set_refusal(Some("That revision is no longer there.".into()), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        rest(cx);
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
        }
        assert!(!cx.update(|_, cx| stage.is_confirming(cx)));
        assert!(cx.debug_bounds("two-stage-refusal").is_some());
        assert!(cx.debug_bounds("button-Restore this revision").is_some());
        let ask_focused = stage.handles[1].clone();
        assert!(
            cx.update(|window, _| ask_focused.is_focused(window)),
            "focus returns to Ask"
        );
        click(cx, "button-Restore this revision");
        assert!(
            cx.update(|_, cx| stage.is_confirming(cx)),
            "Ask works again"
        );
        cx.update(|_, cx| stage.set_refusal(None, cx));
        click(cx, "button-Keep current");
        assert!(cx.debug_bounds("two-stage-refusal").is_none());
    }

    #[gpui::test]
    fn two_stage_without_ask_shows_the_note_and_back_only(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        open_two_stage(&view, cx, Rc::new(Cell::new(0)), false);
        assert!(cx.debug_bounds("two-stage-footer").is_some());
        assert!(cx.debug_bounds("button-Back").is_some());
        assert!(cx.debug_bounds("button-Restore this revision").is_none());
    }

    #[gpui::test]
    fn two_stage_footer_back_closes_the_surface(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        open_two_stage(&view, cx, Rc::new(Cell::new(0)), true);
        click(cx, "button-Back");
        settle(cx);
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 0);
    }

    #[gpui::test]
    fn two_stage_confirmation_is_warning_tinted_without_a_card(cx: &mut TestAppContext) {
        let environment = UiEnvironment::new(UiPreferences::default(), ResolvedAppearance::Light);
        let palette = tokens::palette(environment.appearance());
        let tint = confirmation_tint(&palette);
        assert_ne!(tint, palette.surface, "it is tinted");
        assert_ne!(tint, palette.warning, "and only tinted");
        assert_eq!(mix(0xFF0000, 0x000000, 0.5), 0x800000);
        let confirmation = Confirmation {
            lead: "Restore the whole Arrangement?".into(),
            message: "It becomes a new revision.".into(),
            keep: "Keep current".into(),
            confirm: "Restore entire Arrangement".into(),
            on_confirm: Rc::new(|_, _| {}),
        };
        let mut row = confirmation_row(&confirmation, &palette, environment);
        let widths = row.style().border_widths.clone();
        assert!(
            widths.top.is_none()
                && widths.left.is_none()
                && widths.right.is_none()
                && widths.bottom.is_none(),
            "an uncarded row has no border"
        );
        assert!(row.style().box_shadow.is_none(), "and no shadow");
        assert!(row.style().background.is_none(), "and no fill of its own");
        let mut footer = confirmation_footer(&palette, environment);
        assert!(
            footer.style().background.is_some(),
            "the footer carries the tint"
        );
        assert!(footer.style().box_shadow.is_none());

        // And it is what the second stage draws.
        let (view, cx) = open(cx);
        open_two_stage(&view, cx, Rc::new(Cell::new(0)), true);
        click(cx, "button-Restore this revision");
        assert!(cx.debug_bounds("two-stage-message").is_some());
    }

    #[gpui::test]
    fn two_stage_footer_stays_reachable_while_the_body_scrolls(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        open_two_stage(&view, cx, Rc::new(Cell::new(0)), true);
        let viewport = cx.update(|window, _| window.viewport_size());
        let before = cx.debug_bounds("button-Restore this revision").unwrap();
        assert!(
            before.bottom() <= viewport.height,
            "the footer is on screen although the body is 3000px tall"
        );
        let body = cx.debug_bounds("overlay-body-Compare revision").unwrap();
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: body.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-400.0))),
            modifiers: Modifiers::default(),
            touch_phase: gpui::TouchPhase::Moved,
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let after = cx.debug_bounds("button-Restore this revision").unwrap();
        assert_eq!(before, after, "scrolling the body does not move the footer");
        click(cx, "button-Restore this revision");
        assert!(cx.debug_bounds("button-Keep current").is_some());
    }

    #[gpui::test]
    fn back_led_slideover_names_its_back_button_and_closes_only_itself(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        press_invoker(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let parent = view.read_with(cx, |view, _| view.overlay(Surface::Slideover));
        cx.update(|window, cx| host.open(parent, window, cx));
        rest(cx);
        // Where focus is in the surface underneath when the child opens.
        let underneath = view.read_with(cx, |view, cx| {
            view.host.0.read(cx).entries.last().unwrap().focus.clone()
        });
        let closed = Rc::new(Cell::new(0));
        let child_closed = closed.clone();
        cx.update(|window, cx| {
            host.open(
                Overlay::slideover("Compare revision")
                    .back("Back to History")
                    .body(|_, _, _| div().into_any_element())
                    .on_close(move |_, _| child_closed.set(child_closed.get() + 1)),
                window,
                cx,
            )
        });
        rest(cx);
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 3);

        let back = cx
            .debug_bounds("button-Back to History")
            .expect("the Back button is named for what it goes back to");
        cx.simulate_mouse_move(back.center(), None, Modifiers::default());
        cx.executor()
            .advance_clock(crate::primitives::button::TOOLTIP_SHOW_DELAY);
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("control-tooltip").is_some(),
            "tooltip \"Back\""
        );
        let surface = cx.debug_bounds("overlay-Compare revision").unwrap();
        assert!(
            back.center().x < surface.center().x,
            "Back leads the header"
        );

        click(cx, "button-Back to History");
        settle(cx);
        assert_eq!(closed.get(), 1);
        assert_eq!(
            cx.update(|_, cx| host.depth(cx)),
            2,
            "only this surface closed"
        );
        assert_eq!(
            cx.update(|_, cx| host.top(cx)).as_deref(),
            Some("Inspector")
        );
        cx.update(|window, cx| {
            assert!(
                underneath.contains_focused(window, cx),
                "focus returns to where it was underneath"
            );
        });
    }

    #[gpui::test]
    fn back_led_slideover_has_no_close_control_but_escape_and_the_keyboard_work(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let open_back = |cx: &mut gpui::VisualTestContext| {
            let host = host.clone();
            cx.update(|window, cx| {
                host.open(
                    Overlay::slideover("Compare revision")
                        .back("Back to History")
                        .body(|_, _, _| div().into_any_element()),
                    window,
                    cx,
                )
            });
            rest(cx);
        };
        open_back(cx);
        assert!(
            cx.debug_bounds("button-Close").is_none(),
            "no ✕ (Decision 12)"
        );
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!(cx.update(|_, cx| host.depth(cx)), 0, "Escape still closes");

        for key in ["enter", "space"] {
            open_back(cx);
            cx.simulate_keystrokes("tab");
            let keystroke = gpui::Keystroke::parse(key).expect("a parseable key");
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            settle(cx);
            assert_eq!(cx.update(|_, cx| host.depth(cx)), 0, "{key} activates Back");
        }
    }

    #[gpui::test]
    fn a_body_that_scrolls_itself_has_all_the_room_above_the_footer(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|window, cx| {
            host.open(
                Overlay::slideover("Pick one")
                    .own_scroll()
                    .primary("Take it", |_, _| {})
                    .body(|_, _, _| {
                        let tall = div().flex_none().h(px(3000.0));
                        div()
                            .debug_selector(|| "own-body".into())
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(tall)
                            .into_any_element()
                    }),
                window,
                cx,
            )
        });
        rest(cx);
        let body = cx.debug_bounds("overlay-body-Pick one").unwrap();
        let own = cx.debug_bounds("own-body").unwrap();
        let action = cx.debug_bounds("button-Take it").unwrap();
        let padding = px(2.0 * tokens::spacing::GROUP);
        assert!((own.size.height + padding - body.size.height).abs() < px(1.0));
        assert!(own.size.height > px(100.0));
        assert!(body.bottom() <= action.top());
    }

    #[gpui::test]
    fn wide_slideover_is_clamped_to_the_viewport(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        cx.update(|window, cx| {
            host.open(
                Overlay::slideover("Compare revision")
                    .wide()
                    .body(|_, _, _| div().into_any_element()),
                window,
                cx,
            )
        });
        rest(cx);
        let wide = cx.debug_bounds("overlay-Compare revision").unwrap();
        assert_eq!(f32::from(wide.size.width), WIDE_WIDTH, "720 before scale");

        // A parent that is still the default width keeps receding under it.
        cx.update(|window, cx| host.close_top(window, cx));
        settle(cx);
        cx.update(|window, cx| host.open(view.read(cx).overlay(Surface::Slideover), window, cx));
        rest(cx);
        let narrow = cx.debug_bounds("overlay-Inspector").unwrap();
        assert_eq!(f32::from(narrow.size.width), SLIDEOVER_WIDTH);
        cx.update(|window, cx| {
            host.open(
                Overlay::slideover("Compare revision")
                    .wide()
                    .body(|_, _, _| div().into_any_element()),
                window,
                cx,
            )
        });
        rest(cx);
        assert!(
            cx.debug_bounds("overlay-Inspector").is_some(),
            "the parent stays open"
        );

        let viewport = gpui::size(px(500.0), px(600.0));
        cx.simulate_resize(viewport);
        rest(cx);
        let clamped = cx.debug_bounds("overlay-Compare revision").unwrap();
        assert_eq!(
            f32::from(clamped.size.width),
            500.0 - 2.0 * tokens::density::WORKSPACE_GUTTER_WIDE,
            "it never outgrows the viewport"
        );
    }

    #[gpui::test]
    fn danger_primary_has_the_danger_tone_and_an_accessible_name(cx: &mut TestAppContext) {
        let (view, cx) = open(cx);
        let host = view.read_with(cx, |view, _| view.host.clone());
        let taken = Rc::new(Cell::new(0));
        let on_primary = taken.clone();
        cx.update(|window, cx| {
            host.open(
                Overlay::dialog("Delete permanently?")
                    .primary("Delete permanently", move |_, _| {
                        on_primary.set(on_primary.get() + 1)
                    })
                    .primary_tone(Tone::Danger)
                    .secondary("Cancel", |_, _| {}),
                window,
                cx,
            )
        });
        rest(cx);
        let tone = view.read_with(cx, |view, cx| {
            view.host
                .0
                .read(cx)
                .entries
                .last()
                .unwrap()
                .overlay
                .primary_tone
        });
        assert_eq!(tone, Some(Tone::Danger));
        let palette = tokens::palette(ResolvedAppearance::Light);
        assert_eq!(Tone::Danger.ink(&palette), palette.danger);
        assert_ne!(Tone::Danger.ink(&palette), Tone::Warning.ink(&palette));
        click(cx, "button-Delete permanently");
        assert_eq!(taken.get(), 1, "it is a working, named button");
    }
}
