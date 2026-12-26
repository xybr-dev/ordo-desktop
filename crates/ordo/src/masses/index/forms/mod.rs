//! The slideovers that make a Celebration, change its details, add a Mass and
//! reuse plans for another Celebration, and what they share: asking before typed text is dropped, saving as the one
//! write and saying why a save was refused.

mod add_mass;
mod celebration;
mod copy;
mod reuse;
mod review;
pub(super) mod summary;
mod when;

use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Context, Div, Entity, FontWeight, KeyDownEvent, ParentElement as _, SharedString,
    Styled as _, Subscription, WeakEntity, Window, div, prelude::*, px, rgb,
};
use ui::{
    environment::UiEnvironment,
    overlay::{Overlay, OverlayHost, Toast},
    primitives::{
        Availability,
        field::{FieldEvent, FieldState},
    },
    tokens,
};

use super::{MassesIndex, MassesSource, store::MassesStore};
pub(super) use add_mass::AddMassForm;
pub(super) use celebration::{Before, CelebrationForm};
pub(super) use reuse::ReuseForm;
pub(in crate::masses) use when::{both_clocks, in_the_morning};

pub(crate) use crate::masses::leaving::Then;

/// The title of the question asked before typed text is dropped.
pub(super) const DISCARD_TITLE: &str = "Discard what you typed?";

/// What the forms have in common.
pub(super) trait Fields: 'static {
    /// Whether something was typed or chosen that closing would lose.
    fn typed(&self, cx: &App) -> bool;

    /// The sentence that says what is not saved.
    fn unsaved(&self) -> String;

    fn saving(&self) -> &Saving;

    fn saving_mut(&mut self) -> &mut Saving;

    /// Does what the primary action does, for Enter in a field.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>)
    where
        Self: Sized;

    /// Told that the save was refused, after everything was read again.
    fn refused(&mut self, _window: &mut Window, _cx: &mut Context<Self>)
    where
        Self: Sized,
    {
    }
}

/// Where a form saves, and how its last save went.
pub(super) struct Saving {
    pub index: WeakEntity<MassesIndex>,
    pub store: Entity<MassesStore>,
    pub surface: Surface,
    /// A save is in flight.
    pub busy: bool,
    /// Why the last one was refused.
    pub error: Option<SharedString>,
    /// That reason has not been scrolled into view yet.
    unseen: Rc<Cell<bool>>,
}

impl Saving {
    pub(super) fn new(
        index: WeakEntity<MassesIndex>,
        store: Entity<MassesStore>,
        surface: Surface,
    ) -> Self {
        Self {
            index,
            store,
            surface,
            busy: false,
            error: None,
            unseen: Rc::default(),
        }
    }
}

/// Drops the last refusal once something is changed.
pub(super) fn changed<T: Fields>(form: &mut T, cx: &mut Context<T>) {
    form.saving_mut().error = None;
    cx.notify();
}

/// Calls [`changed`] whenever one of `fields` does.
pub(super) fn watch<T: Fields, const N: usize>(
    fields: [&FieldState; N],
    cx: &mut Context<T>,
) -> [Subscription; N] {
    fields.map(|field| {
        let weak = cx.weak_entity();
        field.subscribe(cx, move |event, cx| {
            if event == FieldEvent::Changed {
                let _ = weak.update(cx, changed);
            }
        })
    })
}

/// Runs `write` as the one write in flight. A refusal stays on the form, after
/// `failed` in a toast if the form is gone. `done` gets what was saved and
/// whether the form was still open.
pub(super) fn save<T: Fields, R: Send + 'static, F>(
    form: &mut T,
    write: impl FnOnce(Rc<dyn MassesSource>) -> F + 'static,
    failed: String,
    done: impl FnOnce(&mut MassesIndex, R, bool, &mut Window, &mut Context<MassesIndex>) + 'static,
    window: &mut Window,
    cx: &mut Context<T>,
) where
    F: Future<Output = Result<R, SharedString>> + 'static,
{
    let saving = form.saving_mut();
    saving.busy = true;
    saving.error = None;
    let task = saving.store.update(cx, |store, cx| store.submit(write, cx));
    // Held, so a save that outlives the slideover is still reported.
    let form = cx.entity();
    window
        .spawn(cx, async move |cx| {
            let outcome = task.await;
            let _ = cx.update(|window, cx| {
                form.update(cx, |form, cx| {
                    settle(form, outcome, &failed, done, window, cx);
                });
            });
        })
        .detach();
    cx.notify();
}

fn settle<T: Fields, R>(
    form: &mut T,
    outcome: Result<R, SharedString>,
    failed: &str,
    done: impl FnOnce(&mut MassesIndex, R, bool, &mut Window, &mut Context<MassesIndex>),
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let saving = form.saving_mut();
    saving.busy = false;
    let open = saving.surface.is_open();
    match outcome {
        Ok(saved) => {
            let index = saving.index.clone();
            let presenting = index
                .upgrade()
                .is_some_and(|index| index.read(cx).presenting);
            // Closing gives the keyboard back to where the form was opened,
            // which must not take it from a Presenter.
            let held = presenting.then(|| window.focused(cx)).flatten();
            saving.surface.close(window, cx);
            if let Some(held) = held {
                held.focus(window, cx);
            }
            let _ = index.update(cx, |index, cx| done(index, saved, open, window, cx));
        }
        Err(reason) if open => {
            saving.error = Some(reason);
            saving.unseen.set(true);
            form.refused(window, cx);
        }
        Err(reason) => {
            let failed = Toast::failure(format!("{failed} {reason}"));
            saving.surface.host.notify(failed, cx);
        }
    }
    cx.notify();
}

/// Where a form's slideover is, and whether it is still open.
#[derive(Clone)]
pub(super) struct Surface {
    pub host: OverlayHost,
    id: Rc<Cell<usize>>,
    open: Rc<Cell<bool>>,
}

impl Surface {
    pub(super) fn new(host: OverlayHost) -> Self {
        Self {
            host,
            id: Rc::default(),
            open: Rc::new(Cell::new(true)),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.get()
    }

    pub(super) fn close(&self, window: &mut Window, cx: &mut App) {
        self.host.close(self.id.get(), window, cx);
    }

    /// Opens `overlay` as the slideover of `form`, with its **Cancel**: it asks
    /// before typed text is dropped and stays while a save is in flight.
    pub(super) fn open<T: Fields>(
        &self,
        overlay: Overlay,
        form: &Entity<T>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (form, asked, open) = (form.clone(), self.clone(), self.open.clone());
        let busy = form.clone();
        let cancel = move |cx: &App| match busy.read(cx).saving().busy {
            true => Availability::Disabled,
            false => Availability::Available,
        };
        let overlay = overlay
            .secondary_gated("Cancel", cancel, |_, _| {})
            .hold_dismissal(move |window, cx| {
                let form = form.read(cx);
                if form.saving().busy {
                    return true;
                }
                if !form.typed(cx) {
                    return false;
                }
                let unsaved = form.unsaved();
                asked.ask_discard(unsaved, None, window, cx);
                true
            })
            .on_close(move |_, _| open.set(false));
        self.id.set(self.host.open(overlay, window, cx));
    }

    /// Asks before the form is dropped, then runs `then`. **Keep editing**
    /// holds the focus, so Enter loses nothing.
    pub(super) fn ask_discard(
        &self,
        unsaved: String,
        then: Option<Then>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.host.top(cx).as_deref() == Some(DISCARD_TITLE) {
            return;
        }
        let keep = cx.focus_handle().tab_stop(true);
        let surface = self.clone();
        let overlay = Overlay::dialog(DISCARD_TITLE)
            .description(unsaved)
            .primary("Keep editing", |_, _| {})
            .primary_focus(&keep)
            .secondary("Discard", move |window, cx| {
                let (surface, then) = (surface.clone(), then.clone());
                // After this dialog has gone, so focus goes back past the form.
                window.defer(cx, move |window, cx| {
                    surface.close(window, cx);
                    if let Some(then) = &then {
                        then(window, cx);
                    }
                });
            });
        self.host.open(overlay, window, cx);
    }
}

/// The form the lists have open.
#[derive(Clone)]
pub(super) enum Form {
    Celebration(Entity<CelebrationForm>),
    AddMass(Entity<AddMassForm>),
    Reuse(Entity<ReuseForm>),
}

impl Form {
    fn fields<'a>(&self, cx: &'a App) -> &'a dyn Fields {
        match self {
            Self::Celebration(form) => form.read(cx),
            Self::AddMass(form) => form.read(cx),
            Self::Reuse(form) => form.read(cx),
        }
    }

    pub(super) fn surface(&self, cx: &App) -> Surface {
        self.fields(cx).saving().surface.clone()
    }

    pub(super) fn is_saving(&self, cx: &App) -> bool {
        self.fields(cx).saving().busy
    }

    /// Calls `then` after every change to the form.
    pub(super) fn on_change(
        &self,
        then: impl Fn(&mut App) + 'static,
        cx: &mut App,
    ) -> Subscription {
        match self {
            Self::Celebration(form) => cx.observe(form, move |_, cx| then(cx)),
            Self::AddMass(form) => cx.observe(form, move |_, cx| then(cx)),
            Self::Reuse(form) => cx.observe(form, move |_, cx| then(cx)),
        }
    }

    /// The sentence that says what closing would lose, if anything.
    pub(super) fn unsaved(&self, cx: &App) -> Option<String> {
        let fields = self.fields(cx);
        let saving = fields.saving();
        let lost = saving.surface.is_open() && !saving.busy && fields.typed(cx);
        lost.then(|| fields.unsaved())
    }
}

/// A small muted line under a control.
pub(super) fn hint(text: impl Into<SharedString>, environment: UiEnvironment) -> Div {
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    div()
        .text_size(px(scale.apply(tokens::typography::META.size)))
        .text_color(rgb(palette.text_muted))
        .child(text.into())
}

/// Why the last save was refused, where the form is, scrolled into view once.
pub(super) fn failure(
    title: &'static str,
    saving: &Saving,
    environment: UiEnvironment,
) -> Option<impl IntoElement + use<>> {
    let (host, unseen) = (saving.surface.host.clone(), saving.unseen.clone());
    let palette = tokens::palette(environment.appearance());
    let scale = environment.preferences().scale;
    saving.error.clone().map(|reason| {
        let said = div()
            .debug_selector(|| "masses-form-error".into())
            .flex()
            .flex_col()
            .text_size(px(scale.apply(tokens::typography::META.size)))
            .text_color(rgb(palette.danger))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(reason);
        div()
            .on_children_prepainted(move |drawn, window, cx| {
                if let Some(drawn) = drawn.first()
                    && unseen.take()
                {
                    host.reveal(*drawn, window, cx);
                }
            })
            .child(said)
    })
}

/// The column a form's controls stand in, where Enter in one of `fields` takes
/// the primary action.
pub(super) fn column<'a, T: Fields>(
    fields: impl IntoIterator<Item = &'a FieldState>,
    environment: UiEnvironment,
    cx: &mut Context<T>,
) -> Div {
    let scale = environment.preferences().scale;
    let typing: Vec<_> = fields
        .into_iter()
        .map(|field| field.focus_handle(cx))
        .collect();
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(scale.apply(tokens::spacing::GROUP)))
        .on_key_down(cx.listener(move |form, event: &KeyDownEvent, window, cx| {
            let typing = typing.iter().any(|field| field.is_focused(window));
            let enter = event.keystroke.key == "enter" && !event.keystroke.modifiers.modified();
            if enter && typing {
                form.enter(window, cx);
                cx.stop_propagation();
            }
        }))
}

/// A control with what goes under it, or its own label over it.
pub(super) fn group(environment: UiEnvironment) -> Div {
    let scale = environment.preferences().scale;
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap(px(scale.apply(tokens::spacing::RELATED_TIGHT)))
}
