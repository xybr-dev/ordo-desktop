//! A reusable entry's typed texts, bound to the session that saves them, and
//! the **Undo** its other changes offer.

use std::{collections::HashMap, hash::Hash};

use gpui::{App, Context, SharedString, Subscription, Window};
use storage::NamedContent;
use ui::{
    overlay::{OverlayHost, Toast},
    primitives::{
        field::{FieldEvent, FieldState},
        text_area::{TextAreaEvent, TextAreaState},
    },
};

use crate::{edit_session::NavigationGuard, library::saving::Saving};

/// One input among those an editor binds.
pub(crate) trait InputSlot: Copy + Eq + Hash + 'static {
    /// One line, typed into a Field; otherwise a text area.
    fn is_line(self) -> bool;
}

/// One text of an entry.
pub(crate) trait TextSlot<C>: InputSlot {
    fn read(self, content: &NamedContent<C>) -> String;

    /// Why what is typed can't be stored.
    fn refusal(self, typed: &str) -> Option<&'static str>;

    /// Puts back what `before` held, while the typed text is refused.
    fn restore(self, content: &mut NamedContent<C>, before: &NamedContent<C>);
}

/// The view holding the inputs.
pub(crate) trait TextHost<S>: Sized + 'static {
    fn text_changed(&mut self, slot: S, cx: &mut Context<Self>);
    fn text_left(&mut self, slot: S, cx: &mut Context<Self>);
}

#[derive(Clone)]
pub(crate) enum Input {
    Line(FieldState),
    Area(TextAreaState),
}

impl Input {
    pub(crate) fn value(&self, cx: &App) -> SharedString {
        match self {
            Self::Line(field) => field.value(cx),
            Self::Area(area) => area.value(cx),
        }
    }

    fn set_value(&self, value: String, window: &mut Window, cx: &mut App) {
        match self {
            Self::Line(field) => field.set_value(value, window, cx),
            Self::Area(area) => area.set_value(value, window, cx),
        }
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Line(field) => field.focus(window, cx),
            Self::Area(area) => area.focus(window, cx),
        }
    }

    #[cfg(test)]
    pub(crate) fn is_focused(&self, window: &Window, cx: &App) -> bool {
        match self {
            Self::Line(field) => field.focus_handle(cx).is_focused(window),
            Self::Area(area) => area.focus_handle(cx).is_focused(window),
        }
    }
}

struct Bound<C> {
    input: Input,
    /// The stored text the input last showed or wrote; `None` loads it again.
    shown: Option<String>,
    /// The entry as this typing session found it.
    before: Option<NamedContent<C>>,
    reason: Option<&'static str>,
    _events: Subscription,
}

/// The inputs of one open entry, made as they are first drawn.
pub(crate) struct Texts<S, C> {
    bound: HashMap<S, Bound<C>>,
}

impl<S, C> Default for Texts<S, C> {
    fn default() -> Self {
        Self {
            bound: HashMap::new(),
        }
    }
}

impl<S: InputSlot, C> Texts<S, C> {
    /// The input for `slot`, showing `stored`, and why what is in it is not
    /// stored.
    pub(crate) fn bind<H: TextHost<S>>(
        &mut self,
        slot: S,
        stored: String,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> (Input, Option<&'static str>) {
        let bound = self.bound.entry(slot).or_insert_with(|| {
            let weak = cx.weak_entity();
            let (input, events) = if slot.is_line() {
                let field = FieldState::new(window, cx);
                let events = field.subscribe(cx, move |event, cx| {
                    let _ = weak.update(cx, |this, cx| match event {
                        FieldEvent::Changed => this.text_changed(slot, cx),
                        FieldEvent::FocusLeft => this.text_left(slot, cx),
                    });
                });
                (Input::Line(field), events)
            } else {
                let area = TextAreaState::new(window, cx);
                let events = area.subscribe(cx, move |event, cx| {
                    let _ = weak.update(cx, |this, cx| match event {
                        TextAreaEvent::Changed => this.text_changed(slot, cx),
                        TextAreaEvent::FocusLeft => this.text_left(slot, cx),
                    });
                });
                (Input::Area(area), events)
            };
            Bound {
                input,
                shown: None,
                before: None,
                reason: None,
                _events: events,
            }
        });
        // Only a stored text that moved replaces what is in the input: Undo,
        // and a choice that changes it.
        if bound.shown.as_deref() != Some(stored.as_str()) {
            bound.input.set_value(stored.clone(), window, cx);
            bound.shown = Some(stored);
            bound.before = None;
            bound.reason = None;
        }
        (bound.input.clone(), bound.reason)
    }

    /// Notes the stored text of `slot` after its owner wrote what was typed,
    /// so that the input keeps it as typed. `None` loads the input again.
    pub(crate) fn wrote(&mut self, slot: S, stored: Option<String>) {
        if let Some(bound) = self.bound.get_mut(&slot) {
            bound.shown = stored;
        }
    }

    /// The input of `slot`, once drawn.
    pub(crate) fn input(&self, slot: S) -> Option<Input> {
        self.bound.get(&slot).map(|bound| bound.input.clone())
    }
}

impl<S: TextSlot<C>, C: Clone + Eq + 'static> Texts<S, C> {
    /// Stores what the input of `slot` holds, with `write`. A refused text
    /// stays in its input and leaves the entry as the typing session found it.
    pub(crate) fn typed(
        &mut self,
        slot: S,
        saving: &Saving<C>,
        write: impl FnOnce(&mut NamedContent<C>, &str),
        cx: &mut App,
    ) {
        let Some(bound) = self.bound.get_mut(&slot) else {
            return;
        };
        let typed = bound.input.value(cx).to_string();
        let before = bound
            .before
            .get_or_insert_with(|| saving.content(cx).clone())
            .clone();
        let reason = slot.refusal(&typed);
        saving.typed(
            |content| match reason {
                Some(_) => slot.restore(content, &before),
                None => write(content, &typed),
            },
            cx,
        );
        bound.shown = Some(slot.read(saving.content(cx)));
        bound.reason = reason;
    }

    /// The keyboard left `slot`, which ends its typing session.
    pub(crate) fn left(&mut self, slot: S, saving: &Saving<C>, cx: &mut App) {
        saving.flush(cx);
        if let Some(bound) = self.bound.get_mut(&slot) {
            bound.before = None;
        }
    }

    /// Every input shows the stored text again, after it was replaced.
    pub(crate) fn reload(&mut self) {
        for bound in self.bound.values_mut() {
            bound.shown = None;
        }
    }

    pub(crate) fn retain(&mut self, keep: impl Fn(S) -> bool) {
        self.bound.retain(|slot, _| keep(*slot));
    }

    #[cfg(test)]
    pub(crate) fn reason(&self, slot: S) -> Option<&'static str> {
        self.bound.get(&slot).and_then(|bound| bound.reason)
    }
}

/// The changes that are steps of their own, and the toast still offering to
/// take the last one back.
pub(crate) struct Changes<C: Clone + Eq + 'static> {
    saving: Saving<C>,
    overlays: OverlayHost,
    toast: Option<SharedString>,
}

impl<C: Clone + Eq + 'static> Changes<C> {
    pub(crate) fn new(saving: Saving<C>, overlays: OverlayHost) -> Self {
        Self {
            saving,
            overlays,
            toast: None,
        }
    }

    /// Takes the toast back, as when the entry is left.
    pub(crate) fn dismiss(&mut self, cx: &mut App) {
        if let Some(toast) = self.toast.take() {
            self.overlays.dismiss_toast(toast, cx);
        }
    }

    /// Makes one change; with `done` its toast has **Undo**. False when nothing
    /// changed or a failed save refuses it.
    pub(crate) fn make(
        &mut self,
        done: Option<String>,
        apply: impl FnOnce(&mut NamedContent<C>),
        cx: &mut App,
    ) -> bool {
        self.dismiss(cx);
        if !self.saving.change(apply, cx) {
            if let Some(refused) = self.saving.held_back(cx) {
                self.overlays.notify(Toast::failure(refused), cx);
            }
            return false;
        }
        if let Some(done) = done {
            // How many changes the session had counted once this one was made.
            let changes = self.saving.changes(cx);
            let (saving, overlays) = (self.saving.clone(), self.overlays.clone());
            let done = SharedString::from(done);
            let toast = Toast::confirmation(done.clone()).undo("Undo", move |window, cx| {
                take_back(&saving, &overlays, changes, window, cx);
            });
            self.toast = Some(done);
            self.overlays.notify(toast, cx);
        }
        true
    }
}

/// A toast's **Undo**, refused once something else has changed.
fn take_back<C: Clone + Eq + 'static>(
    saving: &Saving<C>,
    overlays: &OverlayHost,
    changes: u64,
    window: &mut Window,
    cx: &mut App,
) {
    if saving.changes(cx) != changes {
        let refused = "Not undone: the entry changed after that.";
        overlays.notify(Toast::failure(refused), cx);
        return;
    }
    // A save in flight refuses Undo, so wait for it.
    let flush = saving.request_navigation(cx);
    let (saving, overlays) = (saving.clone(), overlays.clone());
    window
        .spawn(cx, async move |cx| {
            let guard = flush.await;
            let _ = cx.update(|_, cx| {
                if guard == NavigationGuard::Proceed && saving.changes(cx) == changes {
                    saving.step(true, cx);
                } else if let Some(refused) = saving.held_back(cx) {
                    overlays.notify(Toast::failure(refused), cx);
                }
            });
        })
        .detach();
}
