//! Scrolling a part of a page or a pop-up into view when the keyboard reaches
//! it.

use std::{cell::Cell, rc::Rc};

use gpui::{App, Bounds, FocusHandle, IntoElement, Pixels, Styled, Window, canvas};

/// The part last scrolled into view, shared by the parts of one surface.
pub(crate) type Revealed = Rc<Cell<Option<usize>>>;

/// A layer over a `relative` part that calls `reveal` with the part's bounds
/// when the keyboard, held by `focus`, comes into it. `at` tells the part from
/// the others that share `revealed`; no part of them may hold another.
pub(crate) fn follow(
    (at, focus): (usize, FocusHandle),
    revealed: Revealed,
    reveal: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            if focus.contains_focused(window, cx) && revealed.get() != Some(at) {
                revealed.set(Some(at));
                reveal(bounds, window, cx);
            }
        },
        |_, (), _, _| (),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
