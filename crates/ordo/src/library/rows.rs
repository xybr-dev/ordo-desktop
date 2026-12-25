//! What the lists of both reusable editors do with their rows: give a new text
//! the keyboard, and move or remove a row.

use gpui::{App, Context, FocusHandle, SharedString, Window};
use ui::{
    environment::UiEnvironment,
    primitives::{Availability, button::Button},
    tokens,
};

use super::binding::Input;

/// Gives `input` the keyboard after the frame that first draws it.
pub(crate) fn focus_once_drawn(input: Input, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| {
            cx.update(|window, cx| input.focus(window, cx)).ok();
        })
        .detach();
}

/// Where the row at `at` goes, one step up or down among `count`. At an end the
/// button just pressed goes dim and drops the keyboard, so `home` takes it.
pub(crate) fn step_within(
    at: usize,
    up: bool,
    count: usize,
    home: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    let to = if up { at.checked_sub(1) } else { Some(at + 1) };
    let to = to.filter(|to| *to < count)?;
    let end = if up { 0 } else { count - 1 };
    if to == end {
        window.focus(home, cx);
    }
    Some(to)
}

/// One row among its siblings, as its buttons name it.
pub(crate) struct Row {
    /// Tells the buttons of one row from another's.
    pub key: SharedString,
    /// As `Slide 2`.
    pub named: String,
    pub number: usize,
    pub count: usize,
}

/// **Move up**, **Move down** and **Remove** of one row.
pub(crate) fn move_and_remove<E: 'static>(
    row: &Row,
    removable: Availability,
    environment: UiEnvironment,
    moved: impl Fn(&mut E, bool, &mut Window, &mut Context<E>) + Clone + 'static,
    removed: impl Fn(&mut E, &mut Window, &mut Context<E>) + 'static,
    cx: &mut Context<E>,
) -> [Button; 3] {
    let palette = tokens::palette(environment.appearance());
    let Row {
        key,
        named,
        number,
        count,
    } = row;
    let button = |verb: &str, label: &'static str| {
        Button::new(
            SharedString::from(format!("reusable-{verb}-{key}")),
            label,
            environment,
        )
        .on_surface(palette.background)
    };
    let unless = |end: bool| {
        if end {
            Availability::Disabled
        } else {
            Availability::Available
        }
    };
    let step = |verb: &str, label, up: bool, end: bool, cx: &mut Context<E>| {
        let (weak, moved) = (cx.weak_entity(), moved.clone());
        button(verb, label)
            .name(format!("Move {named} {verb}"))
            .availability(unless(end))
            .on_activate(move |window, cx| {
                let _ = weak.update(cx, |this, cx| moved(this, up, window, cx));
            })
    };
    let up = step("up", "Move up", true, *number == 1, cx);
    let down = step("down", "Move down", false, number == count, cx);
    let weak = cx.weak_entity();
    let remove = button("remove", "Remove")
        .name(format!("Remove {named}"))
        .availability(removable)
        .on_activate(move |window, cx| {
            let _ = weak.update(cx, |this, cx| removed(this, window, cx));
        });
    [up, down, remove]
}
