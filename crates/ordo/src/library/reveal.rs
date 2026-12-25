//! Keeps the control that has the keyboard inside the detail pane's scroll, in
//! both reusable editors.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gpui::{
    App, Div, FocusHandle, IntoElement, ParentElement as _, ScrollHandle, SharedString,
    Styled as _, Window, canvas, div, prelude::*,
};

use crate::themes::library::view::reveal;

/// The parts of one editor page. Each part is shown when the keyboard moves
/// into it, and can say whether it has the keyboard.
#[derive(Default)]
pub(crate) struct Reveal {
    scroll: ScrollHandle,
    places: HashMap<SharedString, FocusHandle>,
    /// What had the keyboard when a part was last shown.
    shown: Rc<RefCell<Option<FocusHandle>>>,
    /// The part a press just landed in. It is already in view, and moving it
    /// under the pointer would lose the click.
    pressed: Rc<RefCell<Option<SharedString>>>,
}

impl Reveal {
    /// The scroll the parts of this frame are drawn in.
    pub(crate) fn within(&mut self, scroll: &ScrollHandle) {
        self.scroll = scroll.clone();
    }

    /// The handle to track on the element named `key`.
    pub(crate) fn place(&mut self, key: SharedString, cx: &mut App) -> FocusHandle {
        let handle = self.places.entry(key).or_insert_with(|| cx.focus_handle());
        handle.clone()
    }

    /// Whether the keyboard is inside the element named `key`.
    pub(crate) fn holds(&self, key: &SharedString, window: &Window, cx: &App) -> bool {
        let handle = self.places.get(key);
        handle.is_some_and(|handle| handle.contains_focused(window, cx))
    }

    /// `child`, scrolled into view when the keyboard moves into it.
    pub(crate) fn part(&mut self, key: SharedString, child: impl IntoElement, cx: &mut App) -> Div {
        let handle = self.place(key.clone(), cx);
        let (within, scroll, shown) = (handle.clone(), self.scroll.clone(), self.shown.clone());
        let (pressed, pressing, part) = (self.pressed.clone(), self.pressed.clone(), key.clone());
        let follow = canvas(
            move |bounds, window, cx| {
                if !within.contains_focused(window, cx) {
                    return;
                }
                let by_press = pressed.borrow_mut().take_if(|at| *at == part).is_some();
                let focused = window.focused(cx);
                if *shown.borrow() != focused {
                    shown.replace(focused);
                    if !by_press {
                        reveal(scroll, bounds, window);
                    }
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let (selector, at) = (key.clone(), key);
        div()
            .relative()
            .w_full()
            .debug_selector(move || format!("reusable-part-{selector}"))
            .capture_any_mouse_down(move |_, _, _| {
                pressing.replace(Some(at.clone()));
            })
            .track_focus(&handle)
            .child(child)
            .child(follow)
    }
}
