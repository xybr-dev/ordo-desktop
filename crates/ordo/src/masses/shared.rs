//! What the Masses screens ask, draw and offer in the same way.

use std::{cell::Cell, future::Future, rc::Rc};

use domain::mass_planning::ReadingRole;
use gpui::{
    App, Div, FocusHandle, FontWeight, IntoElement, ParentElement as _, ScrollHandle, SharedString,
    Styled as _, Window, canvas, div, prelude::*, px,
};
use storage::StorageError;
use ui::{
    assets::icon,
    environment::UiEnvironment,
    primitives::{
        Availability,
        selection::{Choice, Menu, SelectionState},
    },
    tokens,
};

use crate::{
    performance::hot_path::{self, HotPathKind},
    songs::StorageSlot,
    themes::{library::view::reveal, runtime::StoreFuture},
};

/// The liturgical roles of a Reading slot, with what the screens call them.
pub(super) const ROLES: [(ReadingRole, &str); 5] = [
    (ReadingRole::FirstReading, "First Reading"),
    (ReadingRole::ResponsorialPsalm, "Responsorial Psalm"),
    (ReadingRole::SecondReading, "Second Reading"),
    (ReadingRole::GospelAcclamation, "Gospel Acclamation"),
    (ReadingRole::Gospel, "Gospel"),
];

/// Asks the open database, or answers that there is none.
pub(super) fn ask<T: 'static, F>(
    slot: &StorageSlot,
    ask: impl FnOnce(&storage::Storage) -> F,
) -> StoreFuture<T>
where
    F: Future<Output = Result<T, StorageError>> + 'static,
{
    hot_path::note(HotPathKind::WorkerSend);
    match slot.with(ask) {
        Some(answer) => Box::pin(answer),
        None => Box::pin(async { Err(StorageError::WorkerUnavailable) }),
    }
}

/// A short state block standing where the records would be.
pub(super) fn note(
    selector: &'static str,
    title: impl Into<SharedString>,
    environment: UiEnvironment,
) -> Div {
    let scale = environment.preferences().scale;
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .items_start()
        .gap(px(scale.apply(tokens::spacing::RELATED)))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title.into()))
}

/// A child of the row of `key` that scrolls the page to it when the keyboard
/// lands on it below the fold. `revealed` is the row last scrolled to.
pub(super) fn follow<K: Copy + PartialEq + 'static>(
    key: K,
    focus: FocusHandle,
    revealed: Rc<Cell<Option<K>>>,
    scroll: ScrollHandle,
) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            if focus.is_focused(window) && revealed.get() != Some(key) {
                revealed.set(Some(key));
                reveal(scroll.clone(), bounds, window);
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Offers `all` and then `names` in a filter, showing the one at `chosen`.
pub(super) fn sync_filter(
    state: &SelectionState,
    all: &'static str,
    names: impl Iterator<Item = SharedString>,
    chosen: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) {
    let choices = std::iter::once(Choice::new(all))
        .chain(names.map(Choice::new))
        .collect();
    state.set_choices(choices, window, cx);
    let at = chosen.map_or(0, |at| at + 1);
    if state.selected(cx) != Some(at) {
        state.select(at, cx);
    }
}

/// The `…` menu of the row called `name`, and what opens it.
pub(super) fn row_menu<A: Copy + 'static>(
    id: SharedString,
    name: &str,
    entries: &[(A, impl Clone + Into<SharedString>, Availability)],
    environment: UiEnvironment,
    window: &mut Window,
    cx: &mut App,
    act: impl Fn(A, &mut Window, &mut App) + 'static,
) -> (Menu, SelectionState) {
    let choices: Vec<Choice> = entries
        .iter()
        .map(|(_, label, availability)| {
            Choice::new(label.clone()).availability(availability.clone())
        })
        .collect();
    let state = SelectionState::keyed(id.clone(), choices.clone(), None, window, cx);
    state.set_choices(choices, window, cx);
    let actions: Vec<A> = entries.iter().map(|(action, ..)| *action).collect();
    let menu = Menu::new(id, format!("More actions for {name}"), &state, environment)
        .icon(icon::ELLIPSIS)
        .on_surface(tokens::palette(environment.appearance()).surface)
        .on_select(move |chosen, window, cx| {
            if let Some(action) = chosen.and_then(|at| actions.get(at).copied()) {
                act(action, window, cx);
            }
        });
    (menu, state)
}
