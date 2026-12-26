//! What the lists of both reusable editors do with their rows: give a new text
//! the keyboard, and move or remove a row.

use std::collections::HashMap;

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

/// Where the row at `at` goes, one step up or down among `count`.
pub(crate) fn step_within(at: usize, up: bool, count: usize) -> Option<usize> {
    let to = if up { at.checked_sub(1) } else { Some(at + 1) };
    to.filter(|to| *to < count)
}

/// The handles of each row's **Move up** and **Move down**, by its key. A row
/// that reaches an end turns one of them off, and the other takes the keyboard.
#[derive(Default)]
pub(crate) struct MoveFocus(HashMap<SharedString, [FocusHandle; 2]>);

impl MoveFocus {
    fn of(&mut self, key: &SharedString, cx: &mut App) -> [FocusHandle; 2] {
        let row = self.0.entry(key.clone());
        row.or_insert_with(|| [cx.focus_handle(), cx.focus_handle()])
            .clone()
    }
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
    focus: &mut MoveFocus,
    removable: Availability,
    environment: UiEnvironment,
    // Says whether the row moved: a refused move leaves the keyboard where it is.
    moved: impl Fn(&mut E, bool, &mut Window, &mut Context<E>) -> bool + Clone + 'static,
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
    let [upward, downward] = focus.of(key, cx);
    let step = |verb: &str, label, up: bool, cx: &mut Context<E>| {
        let (weak, moved) = (cx.weak_entity(), moved.clone());
        let (own, other) = match up {
            true => (&upward, downward.clone()),
            false => (&downward, upward.clone()),
        };
        let end = if up { *number == 1 } else { number == count };
        // The next step in the same direction would leave the list.
        let last = if up {
            *number == 2
        } else {
            number + 1 == *count
        };
        button(verb, label)
            .name(format!("Move {named} {verb}"))
            .availability(unless(end))
            .track_focus(own)
            .on_activate(move |window, cx| {
                let went = weak.update(cx, |this, cx| moved(this, up, window, cx));
                if last && matches!(went, Ok(true)) {
                    window.focus(&other, cx);
                }
            })
    };
    let up = step("up", "Move up", true, cx);
    let down = step("down", "Move down", false, cx);
    let weak = cx.weak_entity();
    let remove = button("remove", "Remove")
        .name(format!("Remove {named}"))
        .availability(removable)
        .on_activate(move |window, cx| {
            let _ = weak.update(cx, |this, cx| removed(this, window, cx));
        });
    [up, down, remove]
}
