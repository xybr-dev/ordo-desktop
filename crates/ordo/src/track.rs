//! A surface that is dragged on, or moved on with the arrow keys: a color
//! field, a strip, or a picture. It draws nothing of its own, and has the
//! arithmetic for what it reports.

use std::{cell::Cell, rc::Rc};

use gpui::{
    AccessibleAction, AppContext as _, Bounds, Context, Div, DragMoveEvent, EmptyView, FocusHandle,
    InteractiveElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Point, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, canvas, div,
};
use ui::{environment::UiEnvironment, primitives::focus_visible};

/// How many steps Shift takes at once.
const LONG_STEP: i32 = 10;

/// What the operator did on a track.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Moved {
    /// Where the pointer is, from 0 to 1 each way; `dragging` once the press
    /// that started it has moved.
    Pointer { x: f32, y: f32, dragging: bool },
    /// Arrow keys: right and down count up. `held` for the repeats of a key
    /// kept down.
    Step { dx: i32, dy: i32, held: bool },
}

impl Moved {
    /// Whether this goes on with the press or drag before it, so that they are
    /// one change.
    pub(crate) fn continues(self) -> bool {
        matches!(
            self,
            Self::Pointer { dragging: true, .. } | Self::Step { held: true, .. }
        )
    }
}

/// `value` moved by `step`, held between 0 and `end`.
pub(crate) fn stepped(value: impl Into<u16>, step: i32, end: u16) -> u16 {
    let moved = i32::from(value.into())
        .saturating_add(step)
        .clamp(0, i32::from(end));
    u16::try_from(moved).unwrap_or(end)
}

/// A share of 0 to 1 as a whole number of `end`.
pub(crate) fn share_of(share: f32, end: u16) -> u16 {
    (share.clamp(0.0, 1.0) * f32::from(end)).round() as u16
}

/// A value of at most 100 in the form percentages are stored.
pub(crate) fn percent(value: u16) -> u8 {
    u8::try_from(value).unwrap_or(100)
}

/// The drag of one track, so that no other follows it.
struct TrackDrag(&'static str);

/// A track that holds the keyboard with `focus` and reports to `on_move`. The
/// caller sizes it, fills it and gives it its accessible value.
pub(crate) fn track(
    id: &'static str,
    name: impl Into<SharedString>,
    focus: &FocusHandle,
    (environment, surface): (UiEnvironment, u32),
    on_move: impl Fn(Moved, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let on_move = Rc::new(on_move);
    let drawn: Rc<Cell<Bounds<Pixels>>> = Rc::default();
    let placed = drawn.clone();
    let (press, drag, keys, more) = (on_move.clone(), on_move.clone(), on_move.clone(), on_move);
    let less = more.clone();
    let element = div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .relative()
        .track_focus(focus)
        .role(Role::Slider)
        .aria_label(name.into())
        .child(
            canvas(move |bounds, _, _| placed.set(bounds), |_, (), _, _| ())
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if let Some((x, y)) = within(drawn.get(), event.position) {
                let dragging = false;
                press(Moved::Pointer { x, y, dragging }, window, cx);
            }
        })
        .on_drag(TrackDrag(id), |_, _, _, cx| {
            cx.new(|_: &mut Context<EmptyView>| EmptyView)
        })
        .on_drag_move(move |event: &DragMoveEvent<TrackDrag>, window, cx| {
            if event.drag(cx).0 == id
                && let Some((x, y)) = within(event.bounds, event.event.position)
            {
                let dragging = true;
                drag(Moved::Pointer { x, y, dragging }, window, cx);
            }
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let modifiers = event.keystroke.modifiers;
            if modifiers.control || modifiers.alt || modifiers.platform {
                return;
            }
            let step = if modifiers.shift { LONG_STEP } else { 1 };
            let (dx, dy) = match event.keystroke.key.as_str() {
                "left" => (-step, 0),
                "right" => (step, 0),
                "up" => (0, -step),
                "down" => (0, step),
                _ => return,
            };
            cx.stop_propagation();
            let held = event.is_held;
            keys(Moved::Step { dx, dy, held }, window, cx);
        })
        .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| {
            let (dx, dy, held) = (1, 0, false);
            more(Moved::Step { dx, dy, held }, window, cx);
        })
        .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| {
            let (dx, dy, held) = (-1, 0, false);
            less(Moved::Step { dx, dy, held }, window, cx);
        });
    focus_visible(element, environment, surface)
}

/// `at` as a share of `bounds` each way, held inside them.
fn within(bounds: Bounds<Pixels>, at: Point<Pixels>) -> Option<(f32, f32)> {
    let share = |at: Pixels, from: Pixels, length: Pixels| {
        let length = f32::from(length);
        (length > 0.0).then(|| (f32::from(at - from) / length).clamp(0.0, 1.0))
    };
    Some((
        share(at.x, bounds.origin.x, bounds.size.width)?,
        share(at.y, bounds.origin.y, bounds.size.height)?,
    ))
}
